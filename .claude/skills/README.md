# Vendored agent skills

Third-party Claude Code skills used for code quality work on this repo. Each folder
keeps its upstream `LICENSE`; only `SKILL.md` and `references/` were copied (no eval
fixtures or scripts).

| Folder | Upstream | Commit | License | Local changes |
|---|---|---|---|---|
| `rust-best-practices` | [morganlinton/BeautifulRust](https://github.com/morganlinton/BeautifulRust) `skills/rust-best-practices` | `355776404b0a115df476401f86e3cbe2bc9cd15d` | MIT | none |
| `rust-review` | [morganlinton/BeautifulRust](https://github.com/morganlinton/BeautifulRust) `skills/rust-review` | `355776404b0a115df476401f86e3cbe2bc9cd15d` | MIT | none |
| `apollo-rust-best-practices` | [apollographql/skills](https://github.com/apollographql/skills) `skills/rust-best-practices` | `02e1fc572a830921a7109d34b566289d05117389` | MIT | renamed (name clash with BeautifulRust); removed `allowed-tools` so cargo commands are not pre-approved |

To update: re-download the upstream folders at a newer commit, re-apply the local
changes above, and update the commit hashes.
