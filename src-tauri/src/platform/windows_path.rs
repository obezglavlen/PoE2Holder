use std::path::Path;

use crate::models::DiscoveryResult;

pub fn validate_game_path(path: &str) -> Option<DiscoveryResult> {
    let folder = Path::new(path);
    if !folder.is_dir() {
        return None;
    }
    let executable = super::EXECUTABLE_NAMES
        .into_iter()
        .find(|name| folder.join(name).is_file())?;
    Some(DiscoveryResult {
        game_path: path.to_owned(),
        log_path: Some(
            folder
                .join("logs")
                .join("Client.txt")
                .to_string_lossy()
                .into_owned(),
        ),
        prefix_path: None,
        config_path: None,
        executable: executable.to_owned(),
        display_name: format!("PoE2 ({executable})"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn manual_game_path_requires_a_supported_executable() {
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = folder.to_str().unwrap();
        assert!(validate_game_path(path).is_none());
        fs::create_dir(&folder).unwrap();
        assert!(validate_game_path(path).is_none());
        for name in [
            "PathOfExileSteam.exe",
            "PathOfExile2.exe",
            "PathOfExile2_x64.exe",
        ] {
            let executable = folder.join(name);
            fs::create_dir(&executable).unwrap();
            assert!(validate_game_path(path).is_none());
            fs::remove_dir(&executable).unwrap();
            fs::write(&executable, []).unwrap();
            let result = validate_game_path(path).unwrap();
            assert_eq!(result.executable, name);
            assert_eq!(result.game_path, path);
            assert_eq!(
                Path::new(result.log_path.as_ref().unwrap()),
                folder.join("logs/Client.txt")
            );
            assert!(result.prefix_path.is_none());
            fs::remove_file(executable).unwrap();
        }
        fs::remove_dir(folder).unwrap();
    }
}
