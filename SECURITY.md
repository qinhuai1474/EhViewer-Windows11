# Security Policy

## Release verification

The standalone EXE and the per-user NSIS installer are unsigned. In PowerShell, replace the placeholder with the downloaded filename.

```powershell
(Get-FileHash -LiteralPath '.\EhViewer-Windows11-x.x.x-x64.exe' -Algorithm SHA256).Hash
(Get-FileHash -LiteralPath '.\EhViewer-Windows11-x.x.x-x64-setup.exe' -Algorithm SHA256).Hash
Get-Content -LiteralPath .\SHA256SUMS.txt
```

Compare the hash with the matching entry in a trusted copy of the release manifest. Do not run the file if the hashes differ. A match verifies file integrity but does not identify the publisher.

## Sensitive data

Windows DPAPI protects saved login cookies, proxy addresses, search history and full backups (`.ehb`). Processes running as the same Windows user may still decrypt them. This protection does not cover downloaded images, the queue database or ordinary preferences JSON.

## Local gallery data

Close v0.2.5 before starting v0.3.0 for the first time. The new version copies the settings and a consistent SQLite snapshot into its own profile. The original profile remains available for rollback. The read-only settings snapshot is DPAPI-protected. The database snapshot is unencrypted and sensitive. Both versions use the same gallery files. Avoid running them together. Demo mode uses separate storage.

Check the target directory before renaming folders. A full scan can include folders outside the queue. The file deletion checkbox is initially off and remembers your last choice, even after cancellation. Check it before confirming. Selecting file deletion permanently removes the corresponding download directory.

## Splitting galleries

The app remembers whether to keep the original collection. If you clear this option, a successful split permanently deletes the original after verification. Merging has a separate remembered option, enabled by default. Clearing it and confirming permanently deletes source folders after the merged pages are verified.

## Restoring backups

Preference JSON contains ordinary settings only. It excludes cookies, proxies, local paths, favorite authors and history.

Full `.ehb` backups use Windows DPAPI and contain login credentials, proxy settings, favorite authors, filter rules, downloads, reading progress, the downloaded gallery index and per-page rotation and mirroring. Use the original Windows account and device. Images and search history are excluded. Back up gallery files separately.

Only restore trusted files. Legacy v0.2.5 full JSON may contain plaintext credentials. Missing index or orientation fields preserve existing rows. Explicit empty lists clear those rows. Restore uses local directory settings.

## Building releases

Keep `Cargo.lock` and use `./build.ps1` for locked builds, path remapping and version checks. Pass `-Installer` to build and hash both files. Use `-Offline` when dependencies are cached.

## Sharing source

Never publish cookies, settings, databases, backups or raw logs. Redact account details, proxy addresses, local paths and gallery information from screenshots and reports.

## Incident response

If credentials leak, revoke affected sessions and rotate exposed proxy credentials. Report the issue privately with a minimal, redacted example.
