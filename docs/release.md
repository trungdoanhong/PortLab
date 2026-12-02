# Releasing PortLab

Releases are built by GitHub Actions ([.github/workflows/release.yml](../.github/workflows/release.yml))
when a `v*` tag is pushed. The workflow builds:

| Platform | Runner | Output |
|---|---|---|
| macOS universal (Apple Silicon + Intel) | `macos-latest`, `--target universal-apple-darwin` | `.dmg`, `.app.tar.gz` (updater) |
| Windows x64 | `windows-latest` | NSIS `-setup.exe`, `.msi` |
| Linux x64 | `ubuntu-22.04` | `.AppImage`, `.deb`, `.rpm` |

Everything is attached to a **draft** GitHub release. Nothing is public until a
maintainer presses *Publish*.

All signing is **optional**. Without secrets the build still succeeds:

| Secret group | Present | Absent |
|---|---|---|
| Updater key | `.sig` files + `latest.json` → in-app updates work | No updater artifacts; installed apps cannot auto-update to this release |
| Apple certificate (+ notarization) | Signed and notarized `.app`/`.dmg`; opens without warnings | Ad-hoc signed; users must click *Open Anyway* (see README) |
| Windows certificate | Signed installers; fewer SmartScreen warnings | Unsigned; SmartScreen *More info → Run anyway* |

## Versioning

PortLab uses [Semantic Versioning](https://semver.org): `MAJOR.MINOR.PATCH`.

- **PATCH** — bug fixes only.
- **MINOR** — new features, backwards compatible (workspace files keep loading).
- **MAJOR** — breaking changes (e.g. workspace schema changes without migration,
  removed plugin/script APIs).
- Pre-releases: `1.2.0-beta.1`, `1.2.0-rc.1`. Tags with a `-` become GitHub
  *pre-releases*; the auto-updater ignores them because it follows
  `releases/latest`.

The version lives in several files; never edit them by hand — use the script:

| File | Field |
|---|---|
| `Cargo.toml` | `[workspace.package] version` (inherited by `portlab-core`, `src-tauri`, `vdev`) |
| `Cargo.lock` | entries of the workspace crates |
| `package.json` / `package-lock.json` | `version` |
| `src-tauri/tauri.conf.json` | `version`, only if present (otherwise Tauri reads the Cargo version) |

```bash
node scripts/bump-version.mjs 1.1.0        # write
node scripts/bump-version.mjs --check      # verify all files agree
```

The release workflow runs `--check <tag version>` first and fails if the tag and
the files disagree.

## One-time setup

### 1. Replace the placeholders

- The repository slug `trungdoanhong/PortLab` appears in docs, `Cargo.toml`
  (`repository`), `src-tauri/tauri.conf.json` (`homepage`, updater `endpoints`)
  and the issue template config. Replace it with the real `owner/repo`.
- `plugins.updater.pubkey` in `src-tauri/tauri.conf.json` — see the next step.

### 2. Updater signing key

The in-app updater only installs updates signed with your private key.

```bash
npx tauri signer generate -w ~/.tauri/portlab.key
```

- Enter a password (recommended) or leave it empty.
- The command prints the **public key**. Paste it into
  `src-tauri/tauri.conf.json` → `plugins.updater.pubkey` and commit.
- Keep `~/.tauri/portlab.key` (the **private key**) and its password in a
  password manager. **If you lose it, existing installations can never
  auto-update again** — users would have to reinstall manually.

Secrets:

| Secret | Value |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | contents of `~/.tauri/portlab.key` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | the password (omit or leave empty if none) |

When `TAURI_SIGNING_PRIVATE_KEY` is set the workflow enables
`bundle.createUpdaterArtifacts` and `tauri-action` uploads `latest.json`, which
the app fetches from
`https://github.com/<owner>/<repo>/releases/latest/download/latest.json`.

### 3. Setting GitHub secrets

Repository → **Settings → Secrets and variables → Actions → New repository secret**,
or with the GitHub CLI:

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/portlab.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD     # prompts for the value
```

Consider putting the secrets in a protected **environment** (e.g. `release`)
restricted to tags if several people have write access.

### 4. macOS signing and notarization (optional)

Requires a paid [Apple Developer Program](https://developer.apple.com/programs/) membership.

1. In Xcode or the developer portal create a **Developer ID Application** certificate.
2. In *Keychain Access*, export the certificate **with its private key** as `portlab.p12`, with a password.
3. Find the identity string:
   ```bash
   security find-identity -v -p codesigning
   # "Developer ID Application: Your Name (TEAMID1234)"
   ```
4. Create an **app-specific password** at [account.apple.com](https://account.apple.com) → *Sign-In and Security*.
5. Set the secrets:

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | `base64 -i portlab.p12` output (one line) |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12` export password |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: Your Name (TEAMID1234)` |
| `APPLE_ID` | your Apple ID e-mail |
| `APPLE_PASSWORD` | the app-specific password |
| `APPLE_TEAM_ID` | `TEAMID1234` |

```bash
base64 -i portlab.p12 | gh secret set APPLE_CERTIFICATE
```

With the first three secrets the app is signed; with all six it is also
notarized (the build takes a few minutes longer while Apple scans it). Without
them the workflow ad-hoc signs (`signingIdentity: "-"`) so the universal app
still launches on Apple Silicon after the user approves it.

### 5. Windows code signing (optional)

You need a code-signing certificate as a password-protected `.pfx` file.

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("portlab.pfx")) | Set-Clipboard
```

| Secret | Value |
|---|---|
| `WINDOWS_CERTIFICATE` | base64 of the `.pfx` |
| `WINDOWS_CERTIFICATE_PASSWORD` | the `.pfx` password |

The workflow imports the certificate into the runner's store and passes its
thumbprint to Tauri (`sha256`, timestamp server `http://timestamp.digicert.com`).

> Most certificates issued since mid-2023 live on a hardware token or cloud HSM
> and cannot be exported as `.pfx`. For those (or for Azure Trusted Signing) use
> Tauri's `bundle.windows.signCommand` instead — see the
> [Tauri Windows signing guide](https://v2.tauri.app/distribute/sign/windows/) —
> and adapt the *Import Windows certificate* step.

## Making a release

1. **Changelog.** In `CHANGELOG.md`, rename `## [Unreleased]` content into a new
   section `## [1.1.0] - YYYY-MM-DD`, leave an empty `## [Unreleased]` above it,
   and update the compare links at the bottom. The workflow copies this section
   into the release notes, so write it for users.
2. **Bump the version.**
   ```bash
   node scripts/bump-version.mjs 1.1.0
   cargo check --workspace          # optional: confirms Cargo.lock is consistent
   ```
3. **Commit and merge** via a pull request (`release: v1.1.0`) so CI runs on all platforms.
4. **Tag** the merge commit on `main` and push the tag:
   ```bash
   git switch main && git pull
   git tag -a v1.1.0 -m "PortLab 1.1.0"
   git push origin v1.1.0
   ```
5. **Watch** *Actions → Release*. The `create-release` job creates the draft;
   the three build jobs upload to it (about 15–25 minutes).
6. **Review the draft** under *Releases*:
   - assets for all three platforms are present (plus `.sig` files and
     `latest.json` if the updater key is configured);
   - download and smoke-test at least one installer per OS
     (connect to a device or a `vdev` port, send, save a workspace);
   - edit the notes if needed.
7. **Publish.** Make sure *Set as the latest release* is ticked (not for
   pre-releases). The updater endpoint `releases/latest/download/latest.json`
   only resolves to published, non-pre-release releases.
8. **Verify the update path**: start the previous version — it should offer the
   update shortly after launch.

## When something goes wrong

- **One platform failed**: fix the cause on `main` if needed, then
  *Re-run failed jobs* — the workflow reuses the existing draft release
  (it looks the draft up by tag) and re-uploads the assets.
- **Need to rebuild from a different commit**: delete the draft release, delete
  the tag (`git push --delete origin v1.1.0 && git tag -d v1.1.0`), fix, and tag again.
- **"versions differ" / "expected X"**: the tag does not match the files — run
  `node scripts/bump-version.mjs <version>`, commit, and re-tag.
- **Updater does not see the release**: the release is still a draft or a
  pre-release, `latest.json` is missing (no `TAURI_SIGNING_PRIVATE_KEY`), or the
  `pubkey` in `tauri.conf.json` does not match the private key.
- **Notarization fails**: check `APPLE_TEAM_ID`, that the app-specific password
  is still valid, and that the Apple Developer agreements are accepted in the portal.
