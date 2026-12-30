# Rules for agents

These rules are for every AI agent that changes this repository, and for people too. Taffy is a Rust workspace; `README.md` lists the documents about how it works.

## Git

`main` always builds and passes its tests. **Never commit to `main` or push to it.** Every change is made on a branch and reaches `main` through a pull request.

1. **Look first.** Run `git status` and `git branch`. If there are changes you didn't make, someone else is working here: don't commit, stash, move or undo them. Work in a clone of your own instead (see below).
2. **Branch from the newest `main`:**
   ```
   git switch main
   git pull --ff-only
   git switch -c feature/short-name
   ```
   Use `feature/` for something new, `fix/` for a bug, `docs/` for documents, `chore/` for tools and upkeep, and `release/` for a new version. One branch holds one feature or fix. To continue unfinished work, use its branch.
3. **Commit small steps that build.** Write the subject as an instruction, such as "Add a bitmap node". Add files by name, then look at `git status`: a new file that isn't added breaks the build for everyone else.
4. **Test before you hand over:** `cargo test --workspace --locked`. If you can't run it, say so.
5. **Open a pull request** into `main` if you may push. Otherwise, tell the user the name of the branch. The title becomes a line in the release notes, so say what changed for someone who uses Taffy.
6. **The user decides when to merge.** Merge only when they ask and CI is green. Use a squash merge, then delete the branch.

Don't rewrite or force-push a branch that others use, skip the hooks with `--no-verify`, or create tags by hand.

Git is the history. Don't make `source-before-*` archives or keep old copies in `_to_delete`: commit on your branch instead.

### Several agents at once

A folder has only one branch checked out, so two agents must not work in the same one. The second one makes a clone outside of it, works there, and sends its branch back. The files in the shared folder don't change:

```
git clone path/to/animation-studio taffy-work
cd taffy-work
git switch -c feature/short-name origin/main
git push origin feature/short-name
```

### Claude with a connected folder

- The shell on the user's computer needs permission to delete files before `git commit` or `git switch` works. Without it, git leaves `.lock` files behind. Ask for it before the first git command that writes.
- That shell may have no Rust. If so, build and test in a clone in the cloud workspace.

## Hooks

Run this once in every clone:

```
git config core.hooksPath .githooks
```

The hooks refuse commits on `main`, commits that leave out new files in `crates/`, and pushes to `main`.

## Code

- Follow the style of the code around you. Don't run `cargo fmt` on files: the code isn't formatted with it, and your change would drown.
- Commit `Cargo.lock` along with changes to dependencies.
- Keep the documents in step with the code, above all `PLAN.md` and `NODES.md`.

Releases are described in `CONTRIBUTING.md`.
