use std::{env, fs, io, path::PathBuf};

fn path() -> io::Result<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".config"))
        })
        .ok_or_else(|| io::Error::other("No configuration directory"))?;
    Ok(config.join("autostart/mvt-music-station.desktop"))
}

pub fn enabled() -> io::Result<bool> {
    match fs::read_to_string(path()?) {
        Ok(s) => Ok(!s.lines().any(|line| {
            matches!(
                line.trim(),
                "Hidden=true" | "X-GNOME-Autostart-enabled=false"
            )
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn set(enable: bool) -> io::Result<()> {
    let path = path()?;
    if !enable {
        return match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let exe = env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
        .unwrap_or(env::current_exe()?);
    let name = exe
        .to_str()
        .filter(|s| !s.contains(['\r', '\n']))
        .ok_or_else(|| io::Error::other("Invalid executable path"))?;
    let command = name
        .replace('\\', r"\\\\")
        .replace('"', r#"\\""#)
        .replace('$', r"\\$")
        .replace('`', r"\\`")
        .replace('%', "%%");
    fs::create_dir_all(path.parent().unwrap())?;
    let entry = include_str!("../linux/mvt-music-station.desktop")
        .replace("Exec=mvt-music-station", &format!("Exec=\"{command}\""));
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::File::create_new(&tmp).and_then(|mut file| {
        use io::Write;
        file.write_all(entry.as_bytes())?;
        fs::rename(&tmp, path)
    })
}

#[test]
fn startup_round_trip() {
    if env::var_os("MVT_ISOLATED_STARTUP_TEST").is_none() {
        return;
    }
    assert!(!enabled().unwrap());
    set(true).unwrap();
    assert!(enabled().unwrap());
    assert!(fs::read_to_string(path().unwrap())
        .unwrap()
        .contains("Exec=\"/"));
    set(false).unwrap();
    assert!(!enabled().unwrap());
}
