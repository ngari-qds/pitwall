use std::path::Path;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Resources {
    pub memory_available: Option<u64>,
    pub memory_total: Option<u64>,
    pub disk_available: Option<u64>,
}

#[cfg(windows)]
pub(crate) fn read(path: &Path) -> Resources {
    use std::os::windows::process::CommandExt;
    let Some(root) = std::env::var_os("SystemRoot") else {
        return Resources::default();
    };
    let shell = Path::new(&root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script = r#"
        $os = Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 4 -ErrorAction SilentlyContinue
        $directory = Get-Item -LiteralPath $env:PITWALL_RESOURCES_PATH -ErrorAction SilentlyContinue
        @{
            memoryAvailable = $(if ($os) { [uint64]$os.FreePhysicalMemory * 1024 })
            memoryTotal = $(if ($os) { [uint64]$os.TotalVisibleMemorySize * 1024 })
            diskAvailable = $directory.PSDrive.Free
        } | ConvertTo-Json -Compress
    "#;
    std::process::Command::new(shell)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("PITWALL_RESOURCES_PATH", path)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| serde_json::from_slice(&out.stdout).ok())
        .unwrap_or_default()
}

#[cfg(not(windows))]
pub(crate) fn read(path: &Path) -> Resources {
    let disk_available = std::process::Command::new("df")
        .arg("-Pk")
        .arg(path)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .last()?
                .split_whitespace()
                .nth(3)?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        });
    let memory = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let figure = |key: &str| -> Option<u64> {
        memory
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    Resources {
        memory_available: figure("MemAvailable:"),
        memory_total: figure("MemTotal:"),
        disk_available,
    }
}
