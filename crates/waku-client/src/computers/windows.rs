//! The same steps on a Windows PC. Its SSH server may start `cmd`, PowerShell
//! or a Unix-like shell, so every step runs in Windows PowerShell, which all of
//! them can start, and which every Windows since version 10 has.
use base64::Engine as _;

#[cfg(test)]
use super::*;

/// Lets the tunnel wait: `sort` reads until its input closes, like `cat`.
pub(super) const WAIT: &str = "sort.exe";

const PRELUDE: &str = r#"$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
try { [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false } catch {}
$ion = [IO.Path]::GetFullPath("$env:USERPROFILE\.local\share\ion-remote"); $run = "$ion\run"
function say($name, $value) { "ION $name=$value" }
trap { say failed ($_.Exception.Message -replace '\s+', ' '); exit 0 }
# Its own files name it, so another Ion on that PC is never mistaken for it.
function running {
  Get-Process waku-daemon -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith("$ion\bin\", [StringComparison]::OrdinalIgnoreCase) } |
    Select-Object -First 1
}
function build_of($process) { Split-Path (Split-Path $process.Path) -Leaf }
"#;
pub(super) const INSPECT: &str = r#"say system Windows; say machine $env:PROCESSOR_ARCHITECTURE; say cores $env:NUMBER_OF_PROCESSORS
Add-Type -AssemblyName Microsoft.VisualBasic
say memory ([math]::Floor((New-Object Microsoft.VisualBasic.Devices.ComputerInfo).TotalPhysicalMemory / 1MB))
if (Test-Path -LiteralPath "$ion\bin\$build\waku-daemon.exe") { say installed yes }
$now = running
if ($now) { say running (build_of $now) }
say done yes
"#;
/// Windows ends everything an SSH connection started when it closes. Its
/// management service starts the daemon instead, so the work goes on.
pub(super) const START: &str = r#"[void][IO.Directory]::CreateDirectory($run)
$lock = $null
for ($tries = 0; -not $lock; $tries++) {
  try { $lock = [IO.File]::Open("$run\lock", 'OpenOrCreate', 'ReadWrite', 'None') }
  catch { if ($tries -gt 40) { throw }; Start-Sleep -Milliseconds 500 }
}
$now = running
if ($now) {
  if ((build_of $now) -ne $build) { say other (build_of $now); exit 0 }
} else {
  $env:ION_DAEMON = "$ion\bin\$build\waku-daemon.exe"; $env:ION_RUN = $run
  if (-not (Test-Path -LiteralPath $env:ION_DAEMON)) { say missing yes; exit 0 }
  $env:WAKU_DAEMON_TOKEN_FILE = "$run\token"
  if (-not (Test-Path -LiteralPath "$run\token")) {
    $bytes = New-Object byte[] 32
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    [IO.File]::WriteAllText("$run\token", [BitConverter]::ToString($bytes).Replace('-', '').ToLower())
  }
  [IO.File]::WriteAllText("$run\ready.json", '')
  $how = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{
    ShowWindow = [uint16]0
    EnvironmentVariables = [string[]](Get-ChildItem env: | Where-Object Name -notlike 'SSH_*' | ForEach-Object { "$($_.Name)=$($_.Value)" })
  }
  $made = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
    CommandLine = 'cmd.exe /d /s /c ""%ION_DAEMON%" --bind 127.0.0.1:0 <nul >"%ION_RUN%\ready.json" 2>"%ION_RUN%\daemon.log""'
    CurrentDirectory = $env:USERPROFILE
    ProcessStartupInformation = $how
  }
  if ($made.ReturnValue -ne 0) { say failed "Windows did not start it (error $($made.ReturnValue))"; exit 0 }
  for ($tries = 0; $tries -lt 100 -and -not (Get-Item -LiteralPath "$run\ready.json").Length; $tries++) {
    if ($tries -gt 15 -and -not (running)) { break }
    Start-Sleep -Milliseconds 200
  }
}
$ready = Get-Content -LiteralPath "$run\ready.json" -TotalCount 1
if ($ready) { say ready $ready; say token (Get-Content -LiteralPath "$run\token" -TotalCount 1) }
else { say failed ((Get-Content -LiteralPath "$run\daemon.log" -Tail 3 -ErrorAction SilentlyContinue) -join ' ') }
"#;
/// The agents it started end with it, as they do elsewhere.
pub(super) const STOP: &str = r#"$now = running
if ($now) {
  $ErrorActionPreference = 'Continue'
  & "$env:SystemRoot\System32\taskkill.exe" /T /F /PID $now.Id 2>&1 | Out-Null
  $ErrorActionPreference = 'Stop'
  for ($tries = 0; $tries -lt 100 -and (running); $tries++) { Start-Sleep -Milliseconds 100 }
  if (running) { say failed 'It did not stop'; exit 0 }
}
say done yes
"#;
/// The archive arrives where the other steps read their script. `tar` reads it
/// itself: over SSH, a large input stalls when PowerShell does the reading.
const INSTALL: &str = r#"$to = "$ion\bin\$build"; $part = "$to.part.$PID"
[void][IO.Directory]::CreateDirectory($part)
try {
  & "$env:SystemRoot\System32\tar.exe" -xzf - -C $part
  if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath "$part\waku-daemon.exe")) { throw 'the download could not be unpacked' }
  if (Test-Path -LiteralPath $to) { [IO.Directory]::Delete($to, $true) }
  [IO.Directory]::Move($part, $to)
  say done yes
} finally { if (Test-Path -LiteralPath $part) { [IO.Directory]::Delete($part, $true) } }
"#;

pub(super) fn script(build: &str, body: &str) -> String {
    format!("$build = '{}'\n{PRELUDE}{body}", build.replace('\'', "''"))
}
/// A command line that every shell passes on unchanged.
fn encoded(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}
/// Runs the script that arrives as input; `cmd` limits a command's length.
pub(super) fn run_input() -> String {
    encoded("Invoke-Expression ([Console]::In.ReadToEnd())")
}
pub(super) fn install(build: &str) -> String {
    encoded(&script(build, INSTALL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_fit_and_need_no_quoting() {
        let install = install("0.1.25-p55");
        // `cmd` refuses longer ones.
        assert!(install.len() < 8_000, "{}", install.len());
        for command in [install, run_input()] {
            assert!(
                command
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " .-+/=".contains(c))
            );
        }
        assert!(script("it's", "").starts_with("$build = 'it''s'\n"));
    }

    /// The real PowerShell of this PC reads every script the way Ion sends it.
    #[cfg(windows)]
    #[test]
    fn powershell_understands_the_scripts() {
        let home = std::env::temp_dir().join(format!("ion-windows-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        let run = |command: &str, input: Vec<u8>| {
            use std::os::windows::process::CommandExt as _;
            let mut shell = program("cmd.exe");
            shell.raw_arg(format!("/d /c {command}"));
            shell.env("USERPROFILE", &home);
            finish(shell, input, QUICK).unwrap()
        };
        let ask = |body: &str| run(&run_input(), script("test-p1", body).into_bytes()).output;
        let found = ask(INSPECT);
        assert_eq!(answer(&found, "system"), Some("Windows"), "{found}");
        assert!(answer(&found, "memory").unwrap().parse::<u64>().unwrap() > 256);
        assert_eq!(answer(&found, "installed"), None);
        assert_eq!(answer(&found, "done"), Some("yes"));
        assert_eq!(answer(&ask(START), "missing"), Some("yes"));
        assert_eq!(answer(&ask(STOP), "done"), Some("yes"));

        let broken = run(&install("test-p1"), b"not an archive".to_vec());
        assert!(answer(&broken.output, "failed").is_some());
        assert!(answer(&broken.output, "done").is_none());
        let bin = home.join(".local/share/ion-remote/bin");
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 0);
        std::fs::remove_dir_all(home).unwrap();
    }
}
