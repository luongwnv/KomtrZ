use std::path::PathBuf;

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
pub fn set(on: bool) -> Result<(), String> {
    let dir = dirs::home_dir().ok_or("no home folder")?.join("Library/LaunchAgents");
    let plist = dir.join("dev.lit.komtrz.plist");
    if !on {
        return match std::fs::remove_file(&plist) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.lit.komtrz</string>
    <key>ProgramArguments</key><array><string>{}</string><string>--background</string></array>
    <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
        exe()?.display()
    );
    std::fs::write(plist, body).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut cmd = std::process::Command::new("reg");
    if on {
        cmd.args(["add", key, "/v", "KomtrZ", "/t", "REG_SZ", "/f", "/d", &format!("\"{}\" --background", exe()?.display())]);
    } else {
        cmd.args(["delete", key, "/v", "KomtrZ", "/f"]);
    }
    let out = cmd.creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
    if out.status.success() || !on { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn set(on: bool) -> Result<(), String> {
    let dir = dirs::config_dir().ok_or("no config folder")?.join("autostart");
    let file = dir.join("komtrz.desktop");
    if !on {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=KomtrZ\nExec=\"{}\" --background\nX-GNOME-Autostart-enabled=true\n",
        exe()?.display()
    );
    std::fs::write(file, body).map_err(|e| e.to_string())
}
