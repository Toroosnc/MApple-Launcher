use std::{
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use crate::models::{AuthEvent, MinecraftAccount};

pub(crate) fn microsoft_login(
    client_id: &str,
    events: &Sender<AuthEvent>,
) -> Result<MinecraftAccount, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("MAppleLauncher/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let device: serde_json::Value = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&[
            ("client_id", client_id),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not start Microsoft device login: {error}"))?;
    let device_code = device["device_code"]
        .as_str()
        .ok_or("Microsoft did not return a device code.")?;
    let user_code = device["user_code"]
        .as_str()
        .ok_or("Microsoft did not return a user code.")?;
    let verification_uri = device["verification_uri"]
        .as_str()
        .unwrap_or("https://microsoft.com/devicelogin");
    let _ = events.send(AuthEvent::DeviceCode {
        user_code: user_code.to_owned(),
        verification_uri: verification_uri.to_owned(),
    });
    let interval = device["interval"].as_u64().unwrap_or(5).max(1);
    let expires_in = device["expires_in"].as_u64().unwrap_or(900);
    let expires_at = Instant::now() + Duration::from_secs(expires_in);
    let microsoft_token = loop {
        if Instant::now() >= expires_at {
            return Err("The Microsoft sign-in code expired. Please try again.".into());
        }
        thread::sleep(Duration::from_secs(interval));
        let response = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client_id),
                ("device_code", device_code),
            ])
            .send()
            .map_err(|error| format!("Microsoft sign-in request failed: {error}"))?;
        let body: serde_json::Value = response
            .json()
            .map_err(|error| format!("Microsoft returned an invalid sign-in response: {error}"))?;
        if let Some(token) = body["access_token"].as_str() {
            break token.to_owned();
        }
        match body["error"].as_str().unwrap_or_default() {
            "authorization_pending" => {}
            "slow_down" => thread::sleep(Duration::from_secs(5)),
            "authorization_declined" => return Err("Microsoft sign-in was declined.".into()),
            "expired_token" => {
                return Err("The Microsoft sign-in code expired. Please try again.".into());
            }
            _ => {
                return Err(body["error_description"]
                    .as_str()
                    .unwrap_or("Microsoft could not complete sign-in.")
                    .to_owned());
            }
        }
    };

    let xbox: serde_json::Value = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={microsoft_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Xbox authentication failed: {error}"))?;
    let xbox_token = xbox["Token"]
        .as_str()
        .ok_or("Xbox returned no user token.")?;
    let user_hash = xbox["DisplayClaims"]["xui"][0]["uhs"]
        .as_str()
        .ok_or("Xbox returned no user identifier.")?;
    let xsts: serde_json::Value = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&serde_json::json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbox_token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Xbox security verification failed. Check that the account has an Xbox profile: {error}"))?;
    let xsts_token = xsts["Token"]
        .as_str()
        .ok_or("Xbox security check returned no token.")?;
    let xuid = xsts["DisplayClaims"]["xui"][0]["xid"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let minecraft: serde_json::Value = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&serde_json::json!({
            "identityToken": format!("XBL3.0 x={user_hash};{xsts_token}")
        }))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Minecraft account verification failed: {error}"))?;
    let minecraft_token = minecraft["access_token"]
        .as_str()
        .ok_or("Minecraft did not return an access token.")?;
    let entitlements: serde_json::Value = client
        .get("https://api.minecraftservices.com/entitlements/mcstore")
        .bearer_auth(minecraft_token)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not verify Minecraft ownership: {error}"))?;
    if !entitlements["items"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            matches!(
                item["name"].as_str(),
                Some("product_minecraft" | "game_minecraft")
            )
        })
    }) {
        return Err("This Microsoft account does not own Minecraft Java Edition.".into());
    }
    let profile: serde_json::Value = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(minecraft_token)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json())
        .map_err(|error| format!("Could not load the Minecraft profile: {error}"))?;
    Ok(MinecraftAccount {
        username: profile["name"]
            .as_str()
            .ok_or("Minecraft profile has no player name.")?
            .to_owned(),
        uuid: profile["id"]
            .as_str()
            .ok_or("Minecraft profile has no player ID.")?
            .to_owned(),
        xuid,
        client_id: client_id.to_owned(),
        access_token: minecraft_token.to_owned(),
    })
}
