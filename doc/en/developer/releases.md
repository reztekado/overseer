# Branches and releases

This page gives the rules for the branches. There is no release of overseer yet. The steps that publish the files will come with the first release.

## Keep the number of branches small

- Only `main` and `release` are permanent.
- Each other branch is for one open pull request, and one pull request has one subject.
- Give the branch a name that shows its subject, for example `sound-card-interface`. A branch that an automatic tool makes can have a different name, but its pull request must have a clear title.
- Delete the branch after the merge, or when you close its pull request. GitHub keeps the pull request and its commits, and the button "Restore branch" brings the branch back.

GitHub can delete each branch automatically after a merge. The project owner sets this one time, on the GitHub website: open the repository, select "Settings", go to "Pull Requests" on the "General" page, and select "Automatically delete head branches". This setting does not delete the branch of a pull request that you close without a merge.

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

## Protect the release branch

These settings prevent an accidental change. The project owner sets them one time, on the GitHub website:

1. Open the repository, and select "Settings", "Rulesets", "New ruleset", "New branch ruleset".
2. Give the name `release`, and set the enforcement status to "Active".
3. In "Target branches", add a target with the pattern `release`.
4. Keep "Restrict deletions" and "Block force pushes" selected.
5. Select "Require a pull request before merging", and permit only the merge type "Merge". Keep the number of approvals at 0, because the owner cannot approve their own pull request.
6. Select "Require status checks to pass", and add all the checks of the workflow. Do not select "Require branches to be up to date before merging", because it asks you to merge `release` into `main`.
7. Select "Create".
