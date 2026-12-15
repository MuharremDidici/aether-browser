# Aether Browser Windows UI E2E & Regression Gate

Automated real-window Win32 UI E2E and footprint regression gate (`PRD-01` `FR-3`).

## Usage

Run via pnpm (from repo root, after building `target\release\aether-browser.exe`):

```powershell
pnpm test:e2e:win
```

Or run directly in Windows PowerShell 5.1 or PowerShell 7+ against any binary path:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/ui-e2e-gate.ps1 -ExePath C:\path\to\aether-browser.exe -OutJson out\ui-e2e-report.json
```

### Parameters

| Parameter | Default | Description |
| :--- | :--- | :--- |
| `-ExePath` | `target\release\aether-browser.exe` | Target Aether Browser executable to test. |
| `-OutJson` | `out\ui-e2e-report.json` | Output path for structured JSON gate report. |
| `-MaxBootMs` | `2500` | Maximum cold window visibility latency in ms (PRD target `< 1500 ms` warm/local, `<= 2500 ms` cold CI margin). |
| `-SettleMs` | `6000` | Idle settle delay in ms before reading process/RAM telemetry. |
| `-MaxProcs` | `10` | Maximum total processes in the spawned PID tree (`aether-browser.exe` + child `msedgewebview2.exe`). |
| `-MaxHostWsMb` | `75` | Maximum host `aether-browser.exe` Working Set (MB). |
| `-MaxTotalWsMb` | `475` | Maximum total Working Set (MB) across the spawned PID tree. |
| `-MaxTotalPrivMb` | `0` | Optional ceiling for total Private Bytes / commit (MB) across the spawned PID tree (`0` = report-only telemetry; e.g., `325` for strict 1080p idle CI checks). |
| `-KeepTempProfile` | `$false` | Preserve `$env:TEMP\aether-ui-e2e-<guid>` after exit for debugging. |
| `-DryRun` | `$false` | Validate binary, SHA-256, and isolation invariants without launching a window. |

## Safety & Isolation Guarantees

- Launches exclusively with `--data-dir "$TempProfileDir"` and child-scoped `AETHER_DATA_DIR` under `$env:TEMP\aether-ui-e2e-<guid>`.
- Never reads, modifies, or deletes `%APPDATA%\AetherBrowser`, `%LOCALAPPDATA%\AetherBrowser`, or `C:\Program Files\Aether Browser`.
- Tracks and terminates only the exact spawned PID and its verified descendant tree (never kills by image name).
- Verifies `WM_CLOSE` clean exit, `session.active` removal, and `profile.lock` release before deleting the temporary profile directory.
