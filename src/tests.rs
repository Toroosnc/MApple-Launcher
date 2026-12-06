use std::{
    fs,
    io::{Cursor, Read, Write},
    net::TcpListener,
    path::PathBuf,
};

use crate::{game::*, models::*, settings::*, skins::*, window_icon};

#[test]
fn java_version_parser_supports_old_and_current_formats() {
    assert_eq!(java_major_version("java version \"1.8.0_402\""), Some(8));
    assert_eq!(java_major_version("openjdk version \"25.0.1\""), Some(25));
    assert_eq!(java_major_version("java version unavailable"), None);
}

#[test]
fn offline_profiles_use_valid_names_and_standard_offline_uuids() {
    assert!(valid_offline_username("Steve_123"));
    assert!(!valid_offline_username("ab"));
    assert!(!valid_offline_username("name with spaces"));
    assert_eq!(
        offline_uuid("Steve"),
        "5627dd98-e6be-3c21-b8a8-e92344183641"
    );
}

#[test]
fn vanilla_launch_rules_respect_os_and_features() {
    let windows_only = serde_json::json!({
        "rules": [
            {"action": "allow", "os": {"name": "windows"}}
        ]
    });
    assert!(library_allowed(&windows_only, "windows"));
    assert!(!library_allowed(&windows_only, "linux"));

    let demo_only = serde_json::json!({
        "rules": [
            {"action": "allow", "features": {"is_demo_user": true}}
        ]
    });
    assert!(!library_allowed(&demo_only, "linux"));
}

#[test]
fn libraries_identify_native_archives() {
    let lwjgl = serde_json::json!({"name": "org.lwjgl:lwjgl-freetype:3:natives-linux"});
    let netty = serde_json::json!({"name": "io.netty:netty-transport-native-epoll:4:linux-x86_64"});
    assert!(is_native_library(&lwjgl));
    assert!(is_native_library(&netty));
}

#[test]
fn native_libraries_extract_to_the_java_search_directory() {
    let root = std::env::temp_dir().join(format!(
        "mapple-native-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let archive_path = root.join("native.zip");
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("liblwjgl.so", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.write_all(b"test native").unwrap();
    fs::write(&archive_path, archive.finish().unwrap().into_inner()).unwrap();

    extract_natives(&archive_path, &root).unwrap();
    assert_eq!(fs::read(root.join("liblwjgl.so")).unwrap(), b"test native");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn interrupted_downloads_are_retried_before_failing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut first, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        first.read(&mut request).unwrap();
        first
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\ncut")
            .unwrap();
        drop(first);

        let (mut retry, _) = listener.accept().unwrap();
        retry.read(&mut request).unwrap();
        retry
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\ncomplete")
            .unwrap();
    });
    let root = std::env::temp_dir().join(format!(
        "mapple-download-retry-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("artifact.jar");
    let client = reqwest::blocking::Client::new();

    assert!(
        download_verified(
            &client,
            &format!("http://{address}/artifact.jar"),
            &path,
            None
        )
        .unwrap()
    );
    server.join().unwrap();
    assert_eq!(fs::read(path).unwrap(), b"complete");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_files_use_mapple_data_directory() {
    let path = minecraft_data_directory().unwrap();
    assert!(path.ends_with("game"));
    assert!(!path.ends_with(".minecraft"));
}

#[test]
fn memory_recommendation_scales_with_detected_ram_and_reserves_system_memory() {
    assert_eq!(recommended_memory_mb_for(4096), 2048);
    assert_eq!(maximum_memory_mb(4096), 2048);
    assert_eq!(recommended_memory_mb_for(8192), 4096);
    assert_eq!(maximum_memory_mb(8192), 6144);
    assert_eq!(recommended_memory_mb_for(2048), 512);
}

#[test]
fn lwjgl_search_path_matches_native_archive_layout() {
    let path = lwjgl_native_directory(std::path::Path::new("/game/natives"), "linux");
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "x64"
    };
    assert_eq!(
        path,
        PathBuf::from(format!("/game/natives/linux/{arch}/org/lwjgl"))
    );
}

#[test]
fn launch_arguments_expand_placeholders_without_splitting_values() {
    let args = vec![
        serde_json::json!("--username"),
        serde_json::json!("${auth_player_name}"),
    ];
    let expanded = expand_arguments(&args, "linux", &[("${auth_player_name}", "Maple Player")]);
    assert_eq!(expanded, ["--username", "Maple Player"]);
}

#[test]
fn minecraft_paths_reject_parent_traversal() {
    assert!(safe_child(std::path::Path::new("/game"), "../outside.jar").is_err());
    assert_eq!(
        safe_child(std::path::Path::new("/game"), "org/example/lib.jar").unwrap(),
        PathBuf::from("/game/org/example/lib.jar")
    );
}

#[test]
fn fabric_maven_coordinates_map_to_safe_library_paths() {
    let path = fabric_library_path("org.ow2.asm:asm:9.10.1").unwrap();
    assert!(path.ends_with("libraries/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"));
    assert!(fabric_library_path("org.example:../bad:1").is_err());
}

#[test]
fn unchecksummed_fabric_files_are_reused_and_local_changes_are_detected() {
    let root = std::env::temp_dir().join(format!(
        "mapple-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("fabric-loader.jar");
    let checksum = root.join("fabric-loader.mapple-sha1");
    fs::write(&file, b"cached artifact").unwrap();

    assert!(cache_unverified_file(&file, &checksum).unwrap());
    assert!(cache_unverified_file(&file, &checksum).unwrap());
    fs::write(&file, b"changed artifact").unwrap();
    assert!(!cache_unverified_file(&file, &checksum).unwrap());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rimskin_selection_points_at_the_copied_skin_and_autodetects_model() {
    let selection = rimskin_selection("Player", std::path::Path::new("/game/Player.png"), b"skin");
    assert_eq!(selection["name"], "Player");
    assert_eq!(selection["file"], "/game/Player.png");
    assert_eq!(selection["modelMode"], "AUTO");
    assert_eq!(selection["hash"].as_str().unwrap().len(), 64);
}

#[test]
fn removes_stale_skin_support_mods_without_touching_other_mods() {
    let game_dir =
        std::env::temp_dir().join(format!("mapple-skin-mod-cleanup-{}", std::process::id()));
    let mods = game_dir.join("mods");
    fs::create_dir_all(&mods).unwrap();
    fs::write(mods.join("fabric-api-1.21.11.jar"), []).unwrap();
    fs::write(mods.join("rimskin-1.21.11.jar"), []).unwrap();
    fs::write(mods.join("fabric-api-0.168.0+26.3.jar"), []).unwrap();
    fs::write(mods.join("rimskin-1.3-26.3.jar"), []).unwrap();
    fs::write(mods.join("sodium.jar"), []).unwrap();

    remove_offline_skin_mods(&game_dir, "26.3").unwrap();

    assert!(!mods.join("fabric-api-1.21.11.jar").exists());
    assert!(!mods.join("rimskin-1.21.11.jar").exists());
    assert!(mods.join("fabric-api-0.168.0+26.3.jar").exists());
    assert!(mods.join("rimskin-1.3-26.3.jar").exists());
    assert!(mods.join("sodium.jar").exists());
    fs::remove_dir_all(game_dir).unwrap();
}

#[test]
fn existing_settings_default_to_the_classic_skin_model() {
    let settings: Settings = serde_json::from_str(r#"{"version":"1.21.11"}"#).unwrap();
    assert_eq!(settings.skin_variant, "classic");
    assert!(matches!(settings.launch_mode, LaunchMode::Vanilla));
}

#[test]
fn java_argfile_formats_windows_paths_with_spaces() {
    assert_eq!(
        java_argfile_line(r"C:\Program Files\Java\lib\client.jar"),
        r#""C:\\Program Files\\Java\\lib\\client.jar""#
    );
}

#[test]
fn launch_arguments_include_only_one_classpath_option() {
    let mut existing = vec!["-cp".into(), "metadata-classpath".into()];
    replace_classpath_argument(&mut existing, "generated-classpath");
    assert_eq!(existing, ["-cp", "generated-classpath"]);

    let mut duplicate = vec![
        "-cp".into(),
        "first".into(),
        "-Xmx4G".into(),
        "--class-path".into(),
        "second".into(),
    ];
    replace_classpath_argument(&mut duplicate, "generated-classpath");
    assert_eq!(duplicate, ["-Xmx4G", "-cp", "generated-classpath"]);
}

#[test]
fn app_icon_is_a_complete_rgba_image() {
    let icon = window_icon();
    assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    assert!(
        icon.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] != 0)
    );
}
