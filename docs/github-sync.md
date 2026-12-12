# GitHub sync

Snekkie 3.0.0 can keep your saved sessions, snippets and other app data the same on every computer you use. It stores them in one secret gist in your own GitHub account, encrypted with a passphrase only you know. Sync is off until you sign in.

## Set it up

1. Open **Settings → GitHub sync…** and choose **Sign in with GitHub**.
2. Snekkie shows a short code. Choose **Open GitHub**, enter the code at github.com/login/device and approve Snekkie. It asks only for access to your gists.
3. Choose a **sync passphrase** and type it twice. Use the same passphrase on every computer. It can't be recovered if you forget it, because Snekkie never sends it anywhere.
4. Choose **Sync now**.

Do the same on your other computers. Each **Sync now** downloads the gist, merges it with what this computer has and uploads the result.

## What syncs

| Synced | Not synced |
| --- | --- |
| Saved sessions, their folders, favorites, tab colors and connection options | Passwords and passphrases (Snekkie never stores them) |
| Command snippets | Private key files (only a session's key file path syncs) |
| Other app data | Password logging, which always arrives turned off |

Paths in a session, such as its log file or explorer folders, sync as they are and may not exist on another computer.

## How changes are merged

- **The newer edit wins.** Every session and snippet keeps a hidden id and the time it last changed, so renaming a folder or editing a host on one computer updates it everywhere.
- **Deletions carry over.** A session or snippet you delete is deleted on your other computers at their next sync, unless it was edited there after you deleted it. Deletions are remembered for 180 days.
- **Same name, made apart.** If two computers each made a session with the same name, both are kept and one gets " (2)" added.

## Privacy and security

- The gist holds one file, `snekkie-sync.json`, encrypted with AES-256-GCM. The key comes from your passphrase through PBKDF2-HMAC-SHA256 with 600,000 rounds. GitHub, and anyone who sees the gist, learns only its size.
- A wrong passphrase, or a gist file that was changed, is refused and nothing on your computer changes.
- Sync refuses to run when this computer's clock is more than 5 minutes off GitHub's, because the clock decides which edit is newer. Correct the clock and sync again.
- If your sessions file can't be read, sync stops instead of uploading over it.
- Your GitHub sign-in and the sync passphrase are kept in Windows Credential Manager, never in Snekkie's files.
- Snekkie talks only to github.com and api.github.com. Sync pauses in offline mode.
- **Sign out** removes the sign-in and passphrase from this computer. The gist stays in your account until you delete it at gist.github.com, and you can revoke Snekkie's access under GitHub **Settings → Applications**.

## Limits

- Sync runs when you choose **Sync now**. There is no automatic sync yet.
- Sign-in is available on Windows for now. Linux and macOS support needs a secure place to keep the sign-in and will follow.
- If two computers sync at the same moment, Snekkie notices and merges the other's upload before finishing.
