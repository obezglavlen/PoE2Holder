use std::path::{Component, Path, PathBuf};

use crate::models::DiscoveryResult;

/// Read the two quoted fields used by Steam's KeyValues files, including escaped paths.
fn quoted_pair(line: &str) -> Option<(String, String)> {
    let mut chars = line.trim().chars();
    fn quoted(chars: &mut impl Iterator<Item = char>) -> Option<String> {
        if chars.by_ref().find(|c| !c.is_whitespace())? != '"' {
            return None;
        }
        let mut value = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(value),
                '\\' => match chars.next()? {
                    '\\' => value.push('\\'),
                    '"' => value.push('"'),
                    other => {
                        value.push('\\');
                        value.push(other);
                    }
                },
                other => value.push(other),
            }
        }
        None
    }
    Some((quoted(&mut chars)?, quoted(&mut chars)?))
}

pub fn discover_from_roots(
    steam_roots: &[PathBuf],
    game_roots: &[PathBuf],
) -> Vec<DiscoveryResult> {
    let mut candidates = game_roots.to_vec();
    for root in steam_roots {
        let steamapps = root.join("steamapps");
        let mut libraries = vec![steamapps.clone()];
        if let Ok(content) = std::fs::read_to_string(steamapps.join("libraryfolders.vdf")) {
            for (key, value) in content.lines().filter_map(quoted_pair) {
                if key.eq_ignore_ascii_case("path") || key.parse::<u32>().is_ok() {
                    libraries.push(PathBuf::from(value).join("steamapps"));
                }
            }
        }
        for library in libraries {
            let manifest = library.join("appmanifest_2694490.acf");
            let Ok(content) = std::fs::read_to_string(manifest) else {
                continue;
            };
            let Some((_, install_dir)) = content
                .lines()
                .filter_map(quoted_pair)
                .find(|(key, _)| key.eq_ignore_ascii_case("installdir"))
            else {
                continue;
            };
            let mut components = Path::new(&install_dir).components();
            if !matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            ) {
                continue;
            }
            candidates.push(library.join("common").join(install_dir));
        }
    }
    let mut seen = std::collections::HashSet::new();
    candidates
        .into_iter()
        .filter_map(|path| {
            let result = validate_game_path(&path.to_string_lossy())?;
            let identity = std::fs::canonicalize(&path)
                .unwrap_or(path)
                .to_string_lossy()
                .to_lowercase();
            seen.insert(identity).then_some(result)
        })
        .collect()
}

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
    fn discovers_steam_secondary_library_and_deduplicates_results() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let steam = root.join("Steam");
        let library = root.join("Other Library");
        let steamapps = steam.join("steamapps");
        let other_apps = library.join("steamapps");
        let game = other_apps.join("common").join("Custom PoE2");
        fs::create_dir_all(&steamapps).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("PathOfExileSteam.exe"), []).unwrap();
        let escaped = library.to_string_lossy().replace('\\', "\\\\");
        fs::write(
            steamapps.join("libraryfolders.vdf"),
            format!("\"1\"\n{{\n\"path\" \"{escaped}\"\n}}\n"),
        )
        .unwrap();
        fs::write(
            other_apps.join("appmanifest_2694490.acf"),
            "\"installdir\" \"Custom PoE2\"\n",
        )
        .unwrap();
        let results = discover_from_roots(&[steam], std::slice::from_ref(&game));
        assert_eq!(results.len(), 1);
        assert_eq!(Path::new(&results[0].game_path), game);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn steam_manifest_requires_valid_game_and_safe_install_directory() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let steamapps = root.join("steamapps");
        fs::create_dir_all(&steamapps).unwrap();
        let manifest = steamapps.join("appmanifest_2694490.acf");
        fs::write(&manifest, "\"installdir\" \"../outside\"\n").unwrap();
        assert!(discover_from_roots(std::slice::from_ref(&root), &[]).is_empty());
        fs::write(&manifest, "\"installdir\" \"Missing\"\n").unwrap();
        assert!(discover_from_roots(std::slice::from_ref(&root), &[]).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_escaped_steam_paths() {
        assert_eq!(
            quoted_pair(r#" "path" "D:\\Steam Library" "#),
            Some(("path".into(), r"D:\Steam Library".into()))
        );
        assert_eq!(quoted_pair("\"apps\" {"), None);
    }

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
