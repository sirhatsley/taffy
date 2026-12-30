# Working on Taffy

[AGENTS.md](AGENTS.md) has the rules for branches, commits and pull requests. They are the same for people and AI agents. In short: branch from `main`, open a pull request, and squash-merge it when CI is green.

After cloning, turn on the hooks:

```
git config core.hooksPath .githooks
```

## Checks

[CI](.github/workflows/ci.yml) runs for every pull request and for `main`. It runs all tests on Linux, where a software renderer stands in for the GPU. On Windows and macOS it builds everything, and runs the tests that need no GPU.

## Making a release

1. On a `release/0.2.0` branch, change `version` in `Cargo.toml` and run `cargo check --workspace` to update `Cargo.lock`. Merge it through a pull request.
2. On GitHub, open **Actions > Release > Run workflow**, with the branch `main`.

The workflow runs the checks, builds Taffy for Windows, macOS and Linux, and then creates the tag (`v0.2.0`) and the release with the downloads. The version comes from `Cargo.toml`. If anything fails, there is no tag and no release, so it can simply be run again after a fix.

To try the builds without releasing, turn off **Publish**. That works on any branch, and the downloads are on the page of the run.

Versions follow [semantic versioning](https://semver.org). A version with a suffix, such as `0.2.0-beta.1`, is marked as a pre-release.

The programs aren't signed. Windows and macOS warn about them the first time they are opened.

## Protecting `main` on GitHub

This is set up once by the owner: **Settings > Rules > Rulesets > New ruleset > Import a ruleset**, with [.github/rulesets/main.json](.github/rulesets/main.json). GitHub then refuses direct pushes to `main`, and merges without green checks. The names of the checks must match the jobs in `ci.yml`.
