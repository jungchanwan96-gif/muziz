# Notes for coding agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you change anything or open a pull request. In short:

- At most two open pull requests per person at a time. Wait until one is merged or closed before you open another.
- Text people see is American English ("color", "center"), through `tr!` and `locales/en-US/`.
- One pull request, one change. Fill in the [pull request template](.github/pull_request_template.md).
- Before you open it, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` must pass. Then run the app and say what you tried. A build alone is not a check.
- **Version numbering & build size reporting rule (strict base-10 `0..9` per digit)**: Always increment the version on **every** update/fix (both local rebuilds and GitHub releases) and explicitly report the new version AND exact build sizes (`Muziz.app`, release binary, and any APK/DMG/AI model sizes). Each digit rolls over after `9` (`v1.0.9` → `v1.1.0`, `v1.5.9` → `v1.6.0`, `v1.9.9` → `v2.0.0`); never use two-digit minor/patch segments like `v1.5.10` or `v1.5.21`.
