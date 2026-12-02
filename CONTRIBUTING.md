# Contributing to PortLab

Cảm ơn bạn đã quan tâm! Bạn có thể viết issue và pull request bằng **tiếng Việt
hoặc tiếng Anh**. / Thanks for your interest! Issues and pull requests are welcome
in **Vietnamese or English**.

By taking part you agree to follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to help

- **Report bugs** with the [bug report form](https://github.com/trungdoanhong/PortLab/issues/new/choose).
  The USB-serial chip (CH340, CP210x, FTDI…) and OS version matter a lot for
  serial problems — PortLab shows the chip in the device list.
- **Suggest features** — describe the problem first, then the idea.
- **Translate**: every UI string lives in `src/i18n/*.ts` with `vi` and `en`
  entries. Fixes to wording are very welcome.
- **Share templates and plugins**: decoders for your protocol, workspace
  templates for common boards. See [docs/plugins.md](docs/plugins.md).
- **Improve docs**: the [user guide](docs/user-guide.md) ([English](docs/user-guide.en.md)).
- **Write code**: issues labelled `good first issue` are a gentle start.

## Development setup

Everything you need is in **[docs/development.md](docs/development.md)**:
prerequisites per OS, `npm install`, `npm run tauri dev`, tests, and using the
`vdev` virtual device so you don't need hardware. Read
[ARCHITECTURE.md](ARCHITECTURE.md) for how the pieces fit together.

## Pull request checklist

1. Open an issue first for larger changes so we can agree on the approach.
2. Keep PRs focused — one fix or feature per PR.
3. Run the same checks as CI:

   ```bash
   npm run typecheck
   npm test
   cargo fmt --all --check
   cargo clippy --workspace -- -D warnings
   cargo test --workspace
   ```

4. UI text goes through `t()` with **both** `vi` and `en` filled in.
5. Colours and sizes only through the CSS variables in `src/styles/tokens.css`
   (light and dark must both work).
6. Add or update tests for behaviour changes (Rust core: `crates/portlab-core/tests`,
   frontend: `*.test.ts(x)` next to the code).
7. User-visible change? Add a line under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md).
8. Include screenshots or a short clip for UI changes.

## Commit messages

Short imperative summary (≤ 72 chars), optionally prefixed with the area:
`serial: retry open when the port is busy`, `ui: hex view column alignment`.

## Licence

PortLab is [MIT licensed](LICENSE). By contributing you agree that your
contribution is released under the same licence.

## Security

Please report vulnerabilities privately — see [SECURITY.md](SECURITY.md).
