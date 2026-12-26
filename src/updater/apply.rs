use std::path::{Path, PathBuf};
use std::process::Command;

const STAGED_BINARY_FILENAME: &str = ".moviebox_update_staged.exe";
const HELPER_SCRIPT_FILENAME: &str = "moviebox_update_helper.bat";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfUpdateOutcome {
    Success,
    RequiresManualUpgrade(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallationEnvironment {
    DirectReplace,
    Homebrew,
    Scoop,
    Termux,
    Flatpak,
    Snap,
    ReadOnly,
    WindowsHelper,
}

impl InstallationEnvironment {
    pub fn upgrade_instruction(&self) -> Option<&'static str> {
        match self {
            Self::Homebrew => {
                Some("This installation is managed by Homebrew. Run: brew upgrade moviebox-nixlek")
            }
            Self::Scoop => {
                Some("This installation is managed by Scoop. Run: scoop update moviebox-nixlek")
            }
            Self::Termux => Some(
                "Android / Termux update: download and run the official installer with 'curl -fsSL https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install-termux.sh -o install-termux.sh && bash install-termux.sh'",
            ),
            Self::Flatpak => Some("Running inside Flatpak. Update via: flatpak update"),
            Self::Snap => {
                Some("Running inside Snap. Update via: sudo snap refresh moviebox-nixlek")
            }
            Self::ReadOnly => {
                Some("Binary directory is not user-writable. Update via system package manager.")
            }
            Self::DirectReplace | Self::WindowsHelper => None,
        }
    }

    pub fn has_managed_notice(&self) -> bool {
        self.upgrade_instruction().is_some()
    }
}

pub fn detect_environment(exe_path: &Path) -> InstallationEnvironment {
    if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
        return InstallationEnvironment::Flatpak;
    }

    if let Some(snap_dir) = std::env::var_os("SNAP") {
        let snap_dir_str = snap_dir.to_string_lossy();
        let exe_str = exe_path.to_string_lossy();
        let is_moviebox_snap = std::env::var("SNAP_NAME")
            .is_ok_and(|name| name.contains("moviebox"))
            || exe_str.starts_with(snap_dir_str.as_ref())
            || exe_str.contains("/snap/moviebox");
        if is_moviebox_snap {
            return InstallationEnvironment::Snap;
        }
    }

    if super::artifact::is_termux_environment() {
        return InstallationEnvironment::Termux;
    }

    if is_homebrew_managed(exe_path) {
        return InstallationEnvironment::Homebrew;
    }
    if is_scoop_managed(exe_path) {
        return InstallationEnvironment::Scoop;
    }
    if cfg!(windows) {
        return InstallationEnvironment::WindowsHelper;
    }

    if !is_writable(exe_path) {
        return InstallationEnvironment::ReadOnly;
    }

    InstallationEnvironment::DirectReplace
}

pub fn is_homebrew_managed(exe_path: &Path) -> bool {
    let check_path = |p: &Path| -> bool {
        let s = p.to_string_lossy();
        s.contains("/Cellar/")
            || s.contains("/opt/homebrew/")
            || s.contains("/usr/local/Cellar/")
            || s.contains("/home/linuxbrew/.linuxbrew/Cellar/")
    };

    if check_path(exe_path) {
        return true;
    }

    if let Ok(canonical) = exe_path.canonicalize() {
        if check_path(&canonical) {
            return true;
        }
    }

    false
}

pub fn is_scoop_managed(exe_path: &Path) -> bool {
    let check_path = |p: &Path| -> bool {
        let s = p.to_string_lossy().to_lowercase().replace('\\', "/");
        s.contains("/scoop/apps/") || s.contains("/scoop/shims/")
    };

    if check_path(exe_path) {
        return true;
    }

    if let Ok(canonical) = exe_path.canonicalize() {
        if check_path(&canonical) {
            return true;
        }
    }

    false
}

pub fn is_writable(exe_path: &Path) -> bool {
    let parent = match exe_path.parent() {
        Some(p) => p,
        None => return false,
    };

    // Use a uniquely created temporary file so a pre-existing file with a
    // predictable name can never be truncated or removed by this probe.
    tempfile::NamedTempFile::new_in(parent).is_ok()
}

pub fn apply_staged_binary(
    staged_path: &Path,
    current_exe: &Path,
) -> Result<SelfUpdateOutcome, String> {
    let env = detect_environment(current_exe);

    if let Some(instruction) = env.upgrade_instruction() {
        return Ok(SelfUpdateOutcome::RequiresManualUpgrade(
            instruction.to_string(),
        ));
    }

    match env {
        InstallationEnvironment::DirectReplace => {
            replace_binary_with_backup(staged_path, current_exe)?;
            Ok(SelfUpdateOutcome::Success)
        }
        InstallationEnvironment::WindowsHelper => {
            let result = spawn_windows_helper(staged_path, current_exe);
            if result.is_err() {
                let _ = std::fs::remove_file(staged_path);
            }
            result.map(|_| SelfUpdateOutcome::Success)
        }
        _ => unreachable!(),
    }
}

pub fn persistent_staging_path(current_exe: &Path) -> PathBuf {
    current_exe.with_file_name(STAGED_BINARY_FILENAME)
}

pub fn stale_update_artifacts(current_exe: &Path) -> Vec<PathBuf> {
    vec![
        current_exe.with_file_name(STAGED_BINARY_FILENAME),
        current_exe.with_file_name(HELPER_SCRIPT_FILENAME),
        current_exe.with_extension("old"),
        current_exe.with_extension("started"),
    ]
}

pub fn cleanup_stale_update_artifacts(current_exe: &Path) {
    for path in stale_update_artifacts(current_exe) {
        let _ = std::fs::remove_file(path);
    }
}

/// Mark the first successful TUI draw after an update and release its backup.
pub fn confirm_update_startup(current_exe: &Path) {
    let backup_path = current_exe.with_extension("old");
    if !backup_path.exists() {
        return;
    }

    #[cfg(windows)]
    {
        let marker_path = current_exe.with_extension("started");
        if std::fs::write(&marker_path, b"started").is_err() {
            return;
        }
    }

    let _ = std::fs::remove_file(backup_path);
}

fn replace_binary_with_backup(staged_path: &Path, current_exe: &Path) -> Result<(), String> {
    let backup_path = current_exe.with_extension("old");
    // A previous backup may be the only recoverable copy after an interrupted
    // update. Never delete or overwrite it automatically.
    if backup_path.exists() {
        return Err(format!(
            "update backup already exists at {}; refusing to overwrite it",
            backup_path.display()
        ));
    }

    if let Err(e) = std::fs::rename(current_exe, &backup_path) {
        if let Err(copy_err) = std::fs::copy(current_exe, &backup_path) {
            return Err(format!(
                "failed to backup existing binary: {e} (copy: {copy_err})"
            ));
        }
    }

    let install_result = match std::fs::rename(staged_path, current_exe) {
        Ok(_) => Ok(()),
        Err(_) => match std::fs::copy(staged_path, current_exe) {
            Ok(_) => {
                let _ = std::fs::remove_file(staged_path);
                Ok(())
            }
            Err(copy_err) => Err(format!("failed to replace binary: {copy_err}")),
        },
    };

    if let Err(err) = install_result {
        if backup_path.exists() {
            if current_exe.exists() {
                let _ = std::fs::remove_file(current_exe);
            }
            let _ = std::fs::rename(&backup_path, current_exe);
        }
        return Err(err);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(current_exe) {
            let mut perms = metadata.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(current_exe, perms);
        }
    }

    // Keep the previous executable until the replacement has successfully
    // started. The new process removes this backup during its startup cleanup.
    Ok(())
}

/// Restore the previous executable if the replacement process could not start.
pub fn rollback_after_failed_restart(current_exe: &Path) -> Result<(), String> {
    let backup_path = current_exe.with_extension("old");
    if !backup_path.exists() {
        return Err(format!(
            "update recovery backup is missing: {}",
            backup_path.display()
        ));
    }

    let failed_path = current_exe.with_extension("failed");
    if failed_path.exists() {
        return Err(format!(
            "failed-update file already exists at {}; refusing to overwrite it",
            failed_path.display()
        ));
    }

    if current_exe.exists() {
        std::fs::rename(current_exe, &failed_path)
            .map_err(|e| format!("could not preserve failed executable: {e}"))?;
    }

    if let Err(error) = std::fs::rename(&backup_path, current_exe) {
        if failed_path.exists() {
            let _ = std::fs::rename(&failed_path, current_exe);
        }
        return Err(format!("could not restore previous executable: {error}"));
    }

    let _ = std::fs::remove_file(failed_path);
    Ok(())
}

fn batch_path(path: &Path) -> String {
    // Percent signs are expanded by cmd.exe even inside quoted arguments.
    // Doubling them preserves literal percent characters in batch files.
    path.to_string_lossy().replace('%', "%%")
}

fn powershell_single_quoted_path(path: &Path) -> String {
    // PowerShell single-quoted strings escape apostrophes by doubling them.
    path.to_string_lossy().replace('\'', "''")
}

fn render_helper_script(staged_path: &Path, current_exe: &Path, pid: u32) -> String {
    let backup_path = current_exe.with_extension("old");
    let marker_path = current_exe.with_extension("started");
    let powershell_current_exe = powershell_single_quoted_path(current_exe);
    let powershell_marker_path = powershell_single_quoted_path(&marker_path);
    let marker_path = batch_path(&marker_path);
    let current_exe = batch_path(current_exe);
    let staged_path = batch_path(staged_path);
    let backup_path = batch_path(&backup_path);
    [
        "@echo off".to_string(),
        ":wait_loop".to_string(),
        format!(
            r#"%SystemRoot%\System32\tasklist.exe /FI "PID eq {pid}" 2>NUL | %SystemRoot%\System32\find.exe "{pid}" >NUL"#
        ),
        "if %ERRORLEVEL% == 0 (".to_string(),
        r#"    %SystemRoot%\System32\timeout.exe /t 1 /nobreak >NUL"#.to_string(),
        "    goto wait_loop".to_string(),
        ")".to_string(),
        format!(r#"if exist "{}" ("#, backup_path),
        r#"    del /f /q "%~f0""#.to_string(),
        "    exit /b 1".to_string(),
        ")".to_string(),
        format!(r#"if exist "{}" ("#, current_exe),
        format!(
            r#"    move /y "{}" "{}" >NUL"#,
            current_exe,
            backup_path
        ),
        "    if errorlevel 1 (".to_string(),
        r#"        del /f /q "%~f0""#.to_string(),
        "        exit /b 1".to_string(),
        "    )".to_string(),
        ")".to_string(),
        "set /a attempts=0".to_string(),
        ":move_loop".to_string(),
        format!(
            r#"move /y "{}" "{}" >NUL 2>&1"#,
            staged_path,
            current_exe
        ),
        "if %ERRORLEVEL% NEQ 0 (".to_string(),
        "    set /a attempts+=1".to_string(),
        "    if %attempts% LSS 10 (".to_string(),
        r#"        %SystemRoot%\System32\timeout.exe /t 1 /nobreak >NUL"#.to_string(),
        "        goto move_loop".to_string(),
        "    )".to_string(),
        format!(
            r#"    if exist "{}" move /y "{}" "{}" >NUL"#,
            backup_path,
            backup_path,
            current_exe
        ),
        r#"    if exist "%~f0" del /f /q "%~f0""#.to_string(),
        "    exit /b 1".to_string(),
        ")".to_string(),
        // Wait for the new app to complete its first successful TUI draw.
        // If startup never reaches that point, terminate it and restore the backup.
        format!(r#"if exist "{}" del /f /q "{}""#, marker_path, marker_path),
        format!(
            r#"powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "try {{ $p = Start-Process -FilePath '{}' -PassThru -ErrorAction Stop; $marker = '{}'; for ($i = 0; $i -lt 300; $i++) {{ if (Test-Path -LiteralPath $marker) {{ exit 0 }}; if (-not (Get-Process -Id $p.Id -ErrorAction SilentlyContinue)) {{ exit 1 }}; Start-Sleep -Milliseconds 100 }}; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; exit 1 }} catch {{ exit 1 }}""#,
            powershell_current_exe,
            powershell_marker_path
        ),
        "if errorlevel 1 goto rollback".to_string(),
        format!(r#"if exist "{}" del /f /q "{}""#, marker_path, marker_path),
        format!(r#"if exist "{}" del /f /q "{}""#, backup_path, backup_path),
        r#"del "%~f0""#.to_string(),
        "exit /b 0".to_string(),
        ":rollback".to_string(),
        format!(r#"if exist "{}" del /f /q "{}""#, current_exe, current_exe),
        format!(r#"if exist "{}" move /y "{}" "{}" >NUL"#, backup_path, backup_path, current_exe),
        r#"del "%~f0""#.to_string(),
    ]
    .join("\r\n")
}
fn spawn_windows_helper(staged_path: &Path, current_exe: &Path) -> Result<(), String> {
    let helper_path = current_exe.with_file_name(HELPER_SCRIPT_FILENAME);
    let pid = std::process::id();

    let script_content = render_helper_script(staged_path, current_exe, pid);

    std::fs::write(&helper_path, script_content)
        .map_err(|e| format!("failed to write Windows update helper: {e}"))?;

    let helper_dir = helper_path
        .parent()
        .ok_or_else(|| "Windows update helper has no parent directory".to_string())?;
    let mut cmd = Command::new("cmd.exe");
    // Run a fixed filename from the helper directory rather than embedding
    // the full user-controlled installation path in cmd.exe's /C command.
    cmd.current_dir(helper_dir)
        // Keep the verb and filename as separate process arguments so the
        // Windows command-line builder does not wrap the whole /C tail in
        // quotes that cmd.exe can mistake for a batch-file path.
        .args(["/D", "/C", "call", HELPER_SCRIPT_FILENAME]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(crate::player::CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
        .map_err(|e| format!("failed to spawn Windows update helper: {e}"))?;

    Ok(())
}

pub fn resolve_executable_path(path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }

    let raw = path.to_string_lossy();
    let without_deleted = raw.strip_suffix(" (deleted)").unwrap_or(&raw);
    let candidate = PathBuf::from(without_deleted);
    if candidate.exists() {
        return candidate;
    }

    if candidate.extension().and_then(|ext| ext.to_str()) == Some("old") {
        let stripped = candidate.with_extension("");
        if stripped.exists() {
            return stripped;
        }
    }

    if let Some(file_name) = candidate.file_name().and_then(|s| s.to_str()) {
        if let Some(base_name) = file_name.strip_suffix(".old") {
            let stripped = candidate.with_file_name(base_name);
            if stripped.exists() {
                return stripped;
            }
        }
    }

    path.to_path_buf()
}

pub fn restart_process(exe_path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let resolved = resolve_executable_path(exe_path);
        let args: Vec<String> = std::env::args().skip(1).collect();
        let err = Command::new(&resolved).args(&args).exec();
        Err(format!(
            "failed to exec restarted process {}: {err}",
            resolved.display()
        ))
    }

    #[cfg(windows)]
    {
        let _ = exe_path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_staging_path_lives_beside_executable() {
        let exe = Path::new("/opt/tools/moviebox-nixlek.exe");
        let staged = persistent_staging_path(exe);
        assert_eq!(staged.parent(), Some(Path::new("/opt/tools")));
        assert!(staged.to_string_lossy().contains("moviebox_update_staged"));
    }

    #[test]
    fn stale_artifacts_cover_staging_and_helper() {
        let exe = Path::new("C:/App/moviebox-nixlek.exe");
        let paths = stale_update_artifacts(exe);
        assert_eq!(paths.len(), 4);
        assert!(
            paths[0]
                .to_string_lossy()
                .contains("moviebox_update_staged")
        );
        assert!(
            paths[1]
                .to_string_lossy()
                .contains("moviebox_update_helper.bat")
        );
        assert_eq!(paths[2], exe.with_extension("old"));
        assert_eq!(paths[3], exe.with_extension("started"));
    }

    #[test]
    fn detects_scoop_managed_environment() {
        let win_path =
            Path::new("C:\\Users\\user\\scoop\\apps\\moviebox-nixlek\\0.1.23\\moviebox-nixlek.exe");
        assert!(is_scoop_managed(win_path));
        assert_eq!(detect_environment(win_path), InstallationEnvironment::Scoop);

        let shim_path = Path::new("C:\\Users\\user\\scoop\\shims\\moviebox-nixlek.exe");
        assert!(is_scoop_managed(shim_path));
        assert_eq!(
            detect_environment(shim_path),
            InstallationEnvironment::Scoop
        );
    }

    #[test]
    fn helper_script_waits_moves_and_preserves_backup_until_restart() {
        let script = render_helper_script(
            Path::new("C:\\App\\update dir\\.moviebox_update_staged.exe"),
            Path::new("C:\\App\\moviebox-nixlek.exe"),
            4242,
        );
        let lines: Vec<&str> = script.split("\r\n").collect();
        assert_eq!(lines[0], "@echo off");
        assert!(script.contains(
            "%SystemRoot%\\System32\\tasklist.exe /FI \"PID eq 4242\" 2>NUL | %SystemRoot%\\System32\\find.exe \"4242\" >NUL"
        ));
        assert!(script.contains(
            "move /y \"C:\\App\\update dir\\.moviebox_update_staged.exe\" \"C:\\App\\moviebox-nixlek.exe\" >NUL 2>&1"
        ));
        assert!(script.contains(":move_loop"));
        assert!(script.contains(r#"if exist "C:\App\moviebox-nixlek.old" ("#));
        assert!(script.contains("if %attempts% LSS 10 ("));
        assert!(script.contains(r#"if exist "C:\App\moviebox-nixlek.exe" ("#));
        assert!(
            script.contains(
                r#"move /y "C:\App\moviebox-nixlek.exe" "C:\App\moviebox-nixlek.old" >NUL"#
            )
        );
        assert!(script.contains("    if errorlevel 1 ("));
        assert!(script.contains("        exit /b 1"));
        assert!(script.contains(
            r#"if exist "C:\App\moviebox-nixlek.old" move /y "C:\App\moviebox-nixlek.old" "C:\App\moviebox-nixlek.exe" >NUL"#
        ));
        assert!(!script.contains("del /f /q \"C:\\App\\update dir\\.moviebox_update_staged.exe\""));
        let launch = script
            .find("Start-Process -FilePath 'C:\\App\\moviebox-nixlek.exe'")
            .unwrap();
        let backup_delete = script
            .find("del /f /q \"C:\\App\\moviebox-nixlek.old\"")
            .unwrap();
        assert!(
            backup_delete > launch,
            "backup must only be deleted after startup verification"
        );
        assert!(script[launch..].contains("Start-Sleep -Milliseconds 100"));
        assert!(script[launch..].contains("Test-Path -LiteralPath $marker"));
        assert!(script[launch..].contains(":rollback"));
        assert!(script.contains("if errorlevel 1 goto rollback"));
        assert_eq!(*lines.last().expect("non-empty"), "del \"%~f0\"");
    }

    #[test]
    fn helper_script_escapes_percent_signs_in_install_paths() {
        let script = render_helper_script(
            Path::new("C:\\Apps\\100% Ready\\.moviebox_update_staged.exe"),
            Path::new("C:\\Apps\\100% Ready\\moviebox-nixlek.exe"),
            4242,
        );
        assert!(script.contains("C:\\Apps\\100%% Ready\\moviebox-nixlek.exe"));
        assert!(script.contains("C:\\Apps\\100%% Ready\\.moviebox_update_staged.exe"));
    }

    #[test]
    fn writable_probe_does_not_touch_predictable_existing_file() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("moviebox-nixlek");
        let probe = temp
            .path()
            .join(format!(".moviebox_write_test_{}", std::process::id()));
        std::fs::write(&probe, b"preserve this file").unwrap();

        assert!(is_writable(&exe));
        assert_eq!(std::fs::read(&probe).unwrap(), b"preserve this file");
    }

    #[test]
    fn cleanup_removes_only_known_artifacts() {
        let dir = std::env::temp_dir().join(format!("mbx_apply_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("moviebox-nixlek.exe");
        std::fs::write(&exe, b"current").unwrap();
        let staged = persistent_staging_path(&exe);
        std::fs::write(&staged, b"staged").unwrap();
        cleanup_stale_update_artifacts(&exe);
        assert!(!staged.exists());
        assert!(exe.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replacement_refuses_to_overwrite_existing_recovery_backup() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("moviebox-nixlek");
        let staged = temp.path().join(".moviebox_update_staged");
        let backup = temp.path().join("moviebox-nixlek.old");
        std::fs::write(&current, b"current-version").unwrap();
        std::fs::write(&staged, b"new-version").unwrap();
        std::fs::write(&backup, b"previous-recovery-copy").unwrap();

        let error = replace_binary_with_backup(&staged, &current).unwrap_err();

        assert!(error.contains("backup already exists"));
        assert_eq!(std::fs::read(&current).unwrap(), b"current-version");
        assert_eq!(std::fs::read(&staged).unwrap(), b"new-version");
        assert_eq!(std::fs::read(&backup).unwrap(), b"previous-recovery-copy");
    }

    #[test]
    fn resolve_executable_path_handles_existing_and_deleted_suffixes() {
        let temp = tempfile::tempdir().unwrap();
        let real_exe = temp.path().join("moviebox-nixlek");
        std::fs::write(&real_exe, b"test-bin").unwrap();

        assert_eq!(resolve_executable_path(&real_exe), real_exe);

        let deleted_path = temp.path().join("moviebox-nixlek (deleted)");
        assert_eq!(resolve_executable_path(&deleted_path), real_exe);

        let old_deleted_path = temp.path().join("moviebox-nixlek.old (deleted)");
        assert_eq!(resolve_executable_path(&old_deleted_path), real_exe);

        let old_path = temp.path().join("moviebox-nixlek.old");
        assert_eq!(resolve_executable_path(&old_path), real_exe);
    }

    #[test]
    fn successful_replacement_keeps_backup_until_startup_confirmation() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("moviebox-nixlek");
        let staged = temp.path().join(".moviebox_update_staged");
        let backup = current.with_extension("old");
        std::fs::write(&current, b"old-binary").unwrap();
        std::fs::write(&staged, b"new-binary").unwrap();

        replace_binary_with_backup(&staged, &current).unwrap();

        assert_eq!(std::fs::read(&current).unwrap(), b"new-binary");
        assert_eq!(std::fs::read(&backup).unwrap(), b"old-binary");
        assert!(!staged.exists());
    }

    #[test]
    fn failed_restart_can_restore_previous_binary() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("moviebox-nixlek");
        let backup = current.with_extension("old");
        std::fs::write(&current, b"new-binary").unwrap();
        std::fs::write(&backup, b"old-binary").unwrap();

        rollback_after_failed_restart(&current).unwrap();

        assert_eq!(std::fs::read(&current).unwrap(), b"old-binary");
        assert!(!backup.exists());
        assert!(!current.with_extension("failed").exists());
    }

    #[cfg(windows)]
    fn compile_windows_fixture(dir: &Path, name: &str, source: &str) -> PathBuf {
        let source_path = dir.join(format!("{name}.rs"));
        let executable_path = dir.join(format!("{name}.exe"));
        std::fs::write(&source_path, source).unwrap();
        let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2021"])
            .arg(&source_path)
            .arg("-o")
            .arg(&executable_path)
            .output()
            .expect("launch rustc for updater fixture");
        assert!(
            output.status.success(),
            "fixture compilation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        executable_path
    }

    #[cfg(windows)]
    fn run_windows_helper(staged: &Path, current: &Path) {
        let helper = current.with_file_name(HELPER_SCRIPT_FILENAME);
        let helper_dir = helper
            .parent()
            .expect("updater helper must have a parent directory");
        std::fs::write(&helper, render_helper_script(staged, current, u32::MAX))
            .expect("write Windows updater helper");

        // Resolve cmd.exe explicitly and invoke the exact helper path. The
        // previous test depended on cmd.exe resolving a relative batch filename
        // from its working directory; that assumption was the source of the
        // recurring "The batch file cannot be found" failure on hosted runners.
        let comspec = std::env::var_os("ComSpec")
            .expect("Windows runner must provide the ComSpec environment variable");
        let helper =
            std::fs::canonicalize(&helper).expect("canonicalize generated Windows updater helper");
        assert!(
            helper.is_file(),
            "updater helper missing: path={}, cwd={}, helper_dir={}, staged_exists={}, current_exists={}",
            helper.display(),
            std::env::current_dir().unwrap_or_default().display(),
            helper_dir.display(),
            staged.exists(),
            current.exists()
        );

        use std::os::windows::process::CommandExt;
        // cmd.exe cannot execute batch files through the Win32 extended-length
        // `\\?\` path prefix returned by canonicalize(). Convert local drive
        // paths back to ordinary DOS form before passing the helper to cmd.exe.
        let helper_cmd_path = helper
            .to_string_lossy()
            .strip_prefix(r"\\?\")
            .unwrap_or_else(|| helper.to_str().expect("updater helper path must be valid UTF-8"));
        let command_tail = format!(" /D /C call \"{helper_cmd_path}\"");
        let output = Command::new(comspec)
            .current_dir(helper_dir)
            .raw_arg(&command_tail)
            .output()
            .unwrap_or_else(|error| {
                panic!(
                    "could not start cmd.exe for helper {} (cwd {}): {error}",
                    helper.display(),
                    helper_dir.display()
                )
            });

        assert!(
            output.status.success(),
            "Windows updater helper failed: status={:?}, helper={}, cwd={}, stdout={}, stderr={}",
            output.status,
            helper.display(),
            helper_dir.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_helper_waits_for_real_relaunch_then_removes_backup() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("moviebox-nixlek.exe");
        let staged = temp.path().join(".moviebox_update_staged.exe");
        let child_marker = temp.path().join("child-started.marker");
        let startup_marker = current.with_extension("started");
        let child_marker_literal = format!("{:?}", child_marker.to_string_lossy());
        let startup_marker_literal = format!("{:?}", startup_marker.to_string_lossy());
        let fixture = compile_windows_fixture(
            temp.path(),
            "replacement-success",
            &format!(
                r#"fn main() {{ std::fs::write({child_marker_literal}, b"launched").unwrap(); std::fs::write({startup_marker_literal}, b"started").unwrap(); }}"#
            ),
        );
        std::fs::write(&current, b"previous-version").unwrap();
        std::fs::copy(fixture, &staged).unwrap();

        run_windows_helper(&staged, &current);

        assert_eq!(std::fs::read(&child_marker).unwrap(), b"launched");
        assert!(current.exists());
        assert!(!current.with_extension("old").exists());
        assert!(!startup_marker.exists());
    }

    #[cfg(windows)]
    #[test]
    fn windows_helper_restores_previous_binary_when_relaunch_fails() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("moviebox-nixlek.exe");
        let staged = temp.path().join(".moviebox_update_staged.exe");
        let fixture = compile_windows_fixture(
            temp.path(),
            "replacement-failure",
            "fn main() { std::process::exit(17); }",
        );
        std::fs::write(&current, b"previous-version").unwrap();
        std::fs::copy(fixture, &staged).unwrap();

        run_windows_helper(&staged, &current);

        assert_eq!(std::fs::read(&current).unwrap(), b"previous-version");
        assert!(!current.with_extension("old").exists());
        assert!(!current.with_extension("failed").exists());
        assert!(!current.with_extension("started").exists());
    }
}
