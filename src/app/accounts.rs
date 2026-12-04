use super::*;

impl Launcher {
    pub(super) fn render_accounts(&mut self, ui: &mut egui::Ui) {
        self.refresh_skin_texture(ui.ctx());
        let skin_texture = self.skin_texture.clone();
        let profiles = self.settings.profiles.clone();
        let has_local_skin = offline_skin_path(self.profile()).is_ok_and(|path| path.is_file());
        Self::heading(ui, "Accounts", "Your profiles stay on this device.");
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("OFFLINE PROFILE").strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label("No sign-in needed");
                });
            });
            ui.add_space(5.0);
            ui.label("Enter a Minecraft username and press Play to start single-player offline. This does not sign you in or authenticate with online servers; use Microsoft sign-in below for authenticated play.");
            if let Some(texture) = &skin_texture {
                Self::skin_preview(ui, texture);
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() - 90.0, 36.0],
                    egui::TextEdit::singleline(&mut self.profile_name)
                        .hint_text("Minecraft username (3-16 letters, numbers, _)"),
                );
                if ui.button("Add profile").clicked() {
                    let name = self.profile_name.trim();
                    if !valid_offline_username(name) {
                        self.status =
                            "Use a Minecraft username with 3–16 letters, numbers, or underscores."
                                .into();
                    } else {
                        self.settings.profiles.push(name.to_owned());
                        self.settings.active_profile = self.settings.profiles.len() - 1;
                        self.profile_name.clear();
                        self.save();
                    }
                }
            });
            if self.account.is_none() {
                ui.add_space(10.0);
                egui::ComboBox::from_id_salt("account_profile")
                    .selected_text(self.profile())
                    .show_ui(ui, |ui| {
                        for (i, profile) in profiles.iter().enumerate() {
                            if ui
                                .selectable_value(&mut self.settings.active_profile, i, profile)
                                .changed()
                            {
                                self.save();
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.label("Offline skin");
                if ui
                    .add_enabled(
                        self.skin_picker_rx.is_none(),
                        egui::Button::new(if self.skin_picker_rx.is_some() {
                            "Choose a skin…"
                        } else {
                            "Choose PNG skin…"
                        }),
                    )
                    .clicked()
                {
                    self.choose_skin();
                }
                if has_local_skin && ui.button("Remove local skin").clicked() {
                    self.remove_skin();
                }
                ui.label(
                    RichText::new("Your skin appears in the launcher preview. For supported Minecraft versions, MApple automatically installs Fabric and a client-only skin mod so it also appears in offline single-player.")
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
            }
        });
        ui.add_space(12.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("MICROSOFT ACCOUNT").strong());
            ui.add_space(8.0);
            if let Some(account) = &self.account {
                ui.label(RichText::new(&account.username).strong().size(17.0));
                ui.label(
                    RichText::new(format!("Minecraft profile · {}", account.uuid))
                        .color(ui.visuals().weak_text_color()),
                );
                if let Some(texture) = &skin_texture {
                    Self::skin_preview(ui, texture);
                }
                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        self.skin_picker_rx.is_none(),
                        egui::Button::new("Choose PNG skin…"),
                    )
                    .clicked()
                {
                    self.choose_skin();
                }
                if has_local_skin && ui.button("Remove selected PNG").clicked() {
                    self.remove_skin();
                }
                egui::ComboBox::from_id_salt("official_skin_variant")
                    .selected_text(if self.settings.skin_variant == "slim" {
                        "Alex model (slim)"
                    } else {
                        "Steve model (classic)"
                    })
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(
                                &mut self.settings.skin_variant,
                                "classic".into(),
                                "Steve model (classic)",
                            )
                            .clicked()
                        {
                            self.save();
                        }
                        if ui
                            .selectable_value(
                                &mut self.settings.skin_variant,
                                "slim".into(),
                                "Alex model (slim)",
                            )
                            .clicked()
                        {
                            self.save();
                        }
                    });
                if ui
                    .add_enabled(
                        self.skin_upload_rx.is_none(),
                        egui::Button::new(if self.skin_upload_rx.is_some() {
                            "Uploading…"
                        } else {
                            "Upload to Minecraft profile"
                        })
                        .fill(ACCENT),
                    )
                    .clicked()
                {
                    self.upload_skin();
                }
                ui.label(
                    RichText::new("Uploading changes the skin on your official Minecraft account. A selected PNG is only uploaded when you press the button.")
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(10.0);
                if ui.button("Sign out and use offline profile").clicked() {
                    self.account = None;
                    self.official_skin = None;
                    self.skin_preview_rx = None;
                    self.skin_upload_rx = None;
                    self.skin_texture_key.clear();
                    self.status =
                        "Signed out. Microsoft access tokens are only held in memory.".into();
                }
            } else {
                ui.label("One-time setup: register a Microsoft public-client app for personal Microsoft accounts, then paste its Application (client) ID here. This opens Microsoft's app-registration portal; if it reports AADSTS50058, sign in again in the browser.");
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.microsoft_client_id)
                            .hint_text("Microsoft Application (client) ID"),
                    )
                    .changed()
                {
                    self.save();
                }
                ui.label(
                    RichText::new(
                        "Register for Personal Microsoft accounts only. Then open Authentication → Advanced settings, enable Allow public client flows, and copy the Application (client) ID from Overview.",
                    )
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
                );
                if ui
                    .add_enabled(
                        self.auth_rx.is_none(),
                        egui::Button::new(if self.settings.microsoft_client_id.trim().is_empty() {
                            "Set up Microsoft in browser"
                        } else {
                            "Continue with Microsoft"
                        })
                        .fill(ACCENT),
                    )
                    .clicked()
                {
                    if self.settings.microsoft_client_id.trim().is_empty() {
                        ui.ctx().open_url(egui::OpenUrl {
                            url: "https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade".into(),
                            new_tab: true,
                        });
                        self.status = "In App registrations, create an app for personal Microsoft accounts. If Microsoft shows AADSTS50058, click Sign in again in the browser.".into();
                    } else {
                        self.begin_microsoft_login();
                    }
                }
                if let (Some(code), Some(url)) = (&self.auth_code, &self.auth_url) {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!("Your sign-in code: {code}"))
                            .strong()
                            .size(19.0),
                    );
                    ui.hyperlink_to("Open Microsoft device login", url);
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Tokens are never saved to launcher settings. You'll sign in again after restarting MApple.").size(12.0).color(ui.visuals().weak_text_color()));
            }
        });
    }
}
