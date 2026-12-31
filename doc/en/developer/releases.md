# Branches and releases

This page gives the rules for the branches. There is no release of overseer yet. The steps that publish the files will come with the first release.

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

## Auto-merge

With auto-merge, GitHub merges a pull request when `All checks` passes. Use it only for a pull request to `main`, and only after the ruleset of `main` is active. Without that ruleset, GitHub does not wait for the checks.

After you enable auto-merge on a pull request, push nothing more to its branch, unless a check fails. Do not use auto-merge for `release`.
