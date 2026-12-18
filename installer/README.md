# Mumo Setup for Windows

The x64 Windows installer uses WixSharp, WiX 4 Burn and a WPF bootstrapper.
The compressed MSI contains `mumo.exe`.
The setup program runs as the current user and needs a writable local folder.
It registers Mumo in the user's Start menu and Installed apps. It leaves user
settings, credentials and history alone.

The setup window uses [Japanese](locales/ja/installer.json) for Japanese Windows
display languages and [English](locales/en/installer.json) otherwise. MSI metadata
stays Japanese across builds. Interactive `/updateonly` shows Retry for transient
failures and Close for other errors or a required Windows restart.
Use `/quiet` for unattended updates that must exit immediately on failure.

Setup embeds the [Japanese privacy policy](../PRIVACY.md) for offline reading.

## Build

Use the x64 MSVC Rust toolchain, a .NET SDK with Windows desktop support and
WiX 4.0.6. On a clean build machine, run these commands once.

```powershell
dotnet tool install --global wix --version 4.0.6
wix extension add -g WixToolset.UI.wixext/4.0.6
wix extension add -g WixToolset.Bal.wixext/4.0.6
wix extension add -g WixToolset.Netfx.wixext/4.0.6
```

Run `cargo xtask package` at the repository root. If `cargo dev` has the debug
xtask executable open, run `cargo run --locked --release -p xtask -- package`.
Both paths build the app, restore the locked NuGet packages,
and produce `installer/output/Mumo_<version>_x64-setup.exe` along with its
SHA-256 checksum file `installer/output/Mumo_<version>_x64-setup.exe.sha256`.
Only distribute the bundle and checksum file. The MSI in `intermediate` is a
private implementation detail. The build does not sign the executable.

The workspace version must be a numeric MSI version (major and minor up to
255, patch up to 65535). Keep both upgrade GUIDs stable. Each build receives
a new MSI product code, so a rebuild of the same version can replace an earlier
build. The MSI owns the install path in `HKCU\Software\Mumo\Setup`.
An update or repair retains that folder. To move Mumo, uninstall first.

## Command line

Run the executable directly to choose a folder or confirm an upgrade. The
default path is `%LOCALAPPDATA%\Programs\Mumo`. Running the same installed
bundle interactively offers removal. Close Mumo before changing its files.

| Option | Effect |
| --- | --- |
| `/?`, `/help` | Show usage |
| `/passive`, `/P` | Start automatically with a progress window |
| `/quiet`, `/S`, `/silent`, `/verysilent` | Run without a wizard and return a process exit code |
| `/updateonly` | Update an existing installation with progress, or return 1605 if absent. Add `/quiet` to hide progress |
| `/repair`, `/uninstall` | Repair or remove the installed bundle. Add `/passive` or `/quiet` to skip confirmation |
| `/currentuser` | Select the only supported installation scope |
| `/DIR="D:\Apps\Mumo"`, `InstallFolder="D:\Apps\Mumo"` | Set a folder on first install |
| `/D=D:\My Apps\Mumo` | NSIS-style folder argument. Put it last when unquoted |
| `/R` | Launch Mumo on successful install, update or repair |
| `/ARGS ...` | After `/R`, forward remaining non-Burn arguments to Mumo |
| `/log <path>` | Write a Burn log and adjacent package logs |
| `/norestart` | Suppress system restart. Setup never initiates a reboot |

WiX 4 consumes `/update` as an install request and `/silent` as quiet mode
before the bootstrapper receives the command line. Use `/updateonly` to avoid
a fresh install. Reserve Burn switches for setup, including after `/ARGS`.
The native app includes an in-app updater (`updater.rs`) that checks GitHub
releases, downloads and verifies the setup executable, and launches it for
an in-place update. To invoke a trusted setup executable manually after app
shutdown:

```powershell
$setup = '.\installer\output\Mumo_0.1.0_x64-setup.exe'
$process = Start-Process -FilePath $setup -ArgumentList '/updateonly /R /norestart' -Wait -PassThru
$process.ExitCode
```

Common return codes include 0 (success), 87 (invalid option or folder),
1602 (cancelled), 1605 (missing installation), 1618 (busy), 1638 (newer
version installed) and 3010 (restart required). Check the log for other
Windows Installer or Burn failures.
