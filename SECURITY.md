# Security Policy

## Release verification

The Windows executable and NSIS installer are unsigned. Compare the SHA-256 hash of the downloaded file with its entry in the same release’s `SHA256SUMS.txt`. If they differ, do not run the file. A matching hash does not authenticate the publisher. See the [PowerShell example](README.md#下载与校验).

## Sensitive data

Never commit or publish:

- `settings.json`, SQLite databases, exported `ehviewer-backup-*.json` files
- E-Hentai / ExHentai cookies, H@H client IPs or passkeys
- proxy URLs containing credentials, private keys, API keys or tokens
- `docs/skill-handoff.md`, build directories or a raw workspace ZIP

Keep `release/` out of Git. For a GitHub Release, upload only the versioned EXE, installer and matching `SHA256SUMS.txt`. Exclude old or running copies.

Portable exports omit session cookies, H@H credentials, local paths, proxy and host overrides, custom DoH URLs, download records and reading progress. Other preferences may still be personal. Review them before sharing.

Redact proxy addresses, credentials, private IPs, local paths and gallery links before sharing diagnostic screenshots.

## Local gallery data

The download index can retain gallery titles and relative folder names after queue removal. Disabling indexing hides reminders but keeps existing records. Clearing the index leaves downloads and images intact. Review rename selections before confirming. Filters can hide selected rows.

## Splitting galleries

**Keep original** is on by default. The app remembers your choice. If you turn it off, the app permanently deletes the original after verifying the copies. Back up images separately before splitting. Settings exports contain no images.

## Restoring backups

Version 2 uses `contains_sensitive_data` to select the import behavior.

- `false` preserves the destination's credentials, paths and custom network fields. Download records and reading progress are left untouched.
- `true` allows sensitive settings to be restored. A supplied downloads array replaces the current download records, even when empty. Reading progress is updated per gallery. Image files are not bundled.
- Version 2 requires a boolean flag. Legacy backups without a version or with version 1 and no flag are treated as full backups. Invalid records and duplicate gallery IDs abort the import. Only import trusted files.

Pause all downloads before a full restore. Review the number of records to be replaced before confirming. The database updates run in one transaction. Folder links are rebuilt only for existing directories matching the configured download layout.

The optional full export is plaintext JSON. Windows DPAPI protects session cookies in the application's settings file. It does not protect exported JSON. If cookie encryption fails, saving returns an error instead of writing plaintext cookies.

## Building releases

Use:

```powershell
pnpm build:release
```

The script remaps local source paths, scans the executable for the current user/repository paths, and refuses to continue if either remains. It also reports unsigned binaries. A valid Windows code-signing certificate is still required before public distribution.

## Sharing source

Share a Git clone/archive rather than copying the development workspace. Ignored build artifacts and local handoff files are not included by Git but are included by ordinary folder ZIP tools.

## Incident response

If a backup containing cookies was shared, invalidate the E-Hentai session by signing out/all sessions where available, then sign in again. If a proxy credential or API key was exposed, rotate it immediately.

Previously committed author metadata or screenshots remain in Git history even after the working tree is cleaned. Removing them completely requires the repository owner to make a deliberate history-rewrite/visibility decision.
