# Branches and releases

This page gives the rules for the branches. There is no final release of overseer yet. The steps that publish its files will come with the first one. There is only the [test build](#the-test-build).

## Keep the number of branches small

- Only `main` and `release` are permanent.
- Each other branch is for one open pull request, and one pull request has one subject.
- Give the branch a name that shows its subject, for example `sound-card-interface`. A branch that an automatic tool makes can have a different name, but its pull request must have a clear title.
- Delete the branch after the merge, or when you close its pull request. GitHub keeps the pull request and its commits, and the button "Restore branch" brings the branch back.

The setting "Automatically delete head branches" of the repository is on, so GitHub deletes the branch after a merge. It does not delete the branch of a pull request that you close without a merge.

## The two permanent branches

| Branch | Use | Cache |
|---|---|---|
| `main` | The daily work. Each change goes into this branch first | Writes the cache, and the pull requests read it |
| `release` | Only the code of the releases | Never reads or writes a cache |

A run on the `release` branch always starts from an empty state. It gets the Fedora packages, Rust and the crates again, compiles everything, does all the checks, and makes the final program.

## Move the code from main to release

Only the project owner does these steps, on the GitHub website:

1. Make sure that all the checks on `main` pass.
2. Open a pull request with `release` as the base and `main` as the compare branch.
3. Wait until all the checks pass. For this branch, a Portuguese page that is not current is an error, and a change of documents only also compiles the program.
4. Select "Create a merge commit". Do not select "Squash and merge" or "Rebase and merge", because the two branches then have different histories.
5. Wait until the run on `release` passes. The checks of the pull request can use the cache of `main`, so only this run shows that the release is correct.

Do not change the code directly in `release`. Correct the error in `main` first, then do these steps again.

## The published files

The files that you publish must be the same files that passed the tests in the run on `release`. Do not compile them again for the publication.

## The test build

After each merge into `main`, if all the checks pass, the workflow `.github/workflows/test-build.yml` makes the files for tests by persons. It publishes them in the release [Test build](https://github.com/reztekado/overseer/releases/tag/test). The user instructions are in [Programs for tests](../user/test-programs.md).

- There is only one test build. Each new one replaces the old one and moves the tag `test`. The names of the files stay the same.
- If `main` has a newer commit at the end of a run, this run publishes nothing. The run of the newer commit does it.
- It contains `overseer` and all the programs in the folders `examples`. A new program goes into it automatically. Add it to the user instructions.
- The AAC library has its own zip file. It must never be in the zip file of the programs, because its licence does not agree with the GPL. Refer to [AAC library](aac.md).
- The workflow never uses a cache. It compiles on the oldest supported Fedora release, and then starts the programs of the same zip files on each system.
- Each zip file contains the licence texts of its parts. If a crate has no licence text, the workflow stops with an error.
- A pull request makes these files only if it changes the workflow or `xtask/src/package.rs`, and it does not publish them. Thus an error that occurs only in the final programs appears after the merge.

If you switch on "immutable releases" in the settings of the repository, GitHub refuses to replace the test build.

To make the same folders on your computer, use these commands:

```
cargo xtask package <folder>
cargo xtask package-aac <library file> <folder>
```

## Protect the permanent branches

Each permanent branch has a ruleset on the GitHub website, in "Settings", "Rulesets". The project owner makes it one time:

| Setting | `main` | `release` |
|---|---|---|
| Enforcement status | Active | Active |
| Target branch | `main` | `release` |
| Restrict deletions | Yes | Yes |
| Block force pushes | Yes | Yes |
| Require a pull request before merging | Yes, with 0 approvals | Yes, with 0 approvals |
| Permitted merge type | Squash | Merge |
| Require status checks to pass | `All checks` | `All checks` |
| Require branches to be up to date before merging | No | No |

- The number of approvals is 0, because the owner cannot approve their own pull request.
- `All checks` is one job of the workflow that waits for all the other jobs. It passes only if they pass. Thus the ruleset stays correct when the list of Fedora or Windows versions changes.
- For `release`, the option "up to date" asks you to merge `release` into `main`, so it must stay off. For `main`, the run after each merge finds two changes that do not operate together.
