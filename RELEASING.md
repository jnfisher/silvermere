# Releasing Silvermere

A release is one pull request. Merging it into `main` tags the merge commit and publishes the
release; nobody pushes a tag by hand.

## Steps

1. **Pick the version.** Patch (`1.0.8` → `1.0.9`) for fixes and small changes, minor for new
   features or new settings, major for a change that breaks existing configs, databases or clients.
2. **Branch from the latest `main` and bump.**

   ```sh
   git fetch origin main && git checkout -b release-1.0.9 origin/main   # any branch name works
   .github/scripts/release-bump.sh 1.0.9
   ```

   The script sets `[workspace.package] version` in `Cargo.toml`, updates the workspace crates in
   `Cargo.lock`, and prints the pull requests and commits merged since the last tag.
3. **Commit** `Cargo.toml` and `Cargo.lock` with the subject `Silvermere 1.0.9` and a body that
   lists the changes for players and operators (there is no CHANGELOG file):

   ```text
   Silvermere 1.0.9

   Since 1.0.8:
   - One line per change, with its issue and PR numbers (#59, #60).
   ```

4. **Open a pull request** titled `Silvermere 1.0.9` with the same list in its body.
5. **Merge it once CI is green**, with a merge commit (not squash), so the "Since" list stays in
   history.

That is all. On the push to `main`, [`tag-release.yml`](.github/workflows/tag-release.yml):

- reads the version from the merged commit's `Cargo.toml`;
- if `v1.0.9` does not exist yet, creates the annotated tag `v1.0.9` ("Silvermere 1.0.9") on that
  commit;
- starts [`release.yml`](.github/workflows/release.yml) on the tag, which builds the four archives,
  `silvermere-mapper.mpackage`, `SHA256SUMS` and the `ghcr.io/jnfisher/silvermere` image, and
  publishes the GitHub release with generated notes. It takes about 13 minutes.

A merge that does not change the version (most merges) creates no tag. A merge that does change it
is a release: only bump the version in a release pull request.

## Safety checks

- The tag is named after the version in the commit it lands on, so it cannot sit on a commit that
  still carries the old version.
- `release.yml` refuses to build a tag that does not match its commit's `Cargo.toml` (its `check`
  job). A tag pushed by hand before the bump merged fails there, before anything is published.

## When something fails

- **The tag job failed** (no tag was made): fix the cause, then run *tag-release* on `main` from the
  Actions tab ("Run workflow"). It does nothing if the tag already exists.
- **The release run failed after the tag was made**: re-run its failed jobs, or run *release* from
  the Actions tab with "Use workflow from" set to the tag (`v1.0.9`) and *dry_run* unchecked.
- **A release went out wrong:** do not move the tag. Fix it on `main` and release the next patch
  version.

## Dry run

*release* from the Actions tab on a branch, with *dry_run* checked (the default), builds every
archive and the image and publishes nothing. The archives are named `…-X.Y.Z-dryrun-…`.

## For Claude sessions

When John says "cut a release": follow the steps above, choosing the next patch version unless he
names one or the changes call for a minor bump. Open the pull request, wait for CI to pass, and
merge it with a merge commit; his request is the go-ahead. If the merge is refused, ask him to
press Merge. Then watch the *release* run for the tag and reply with the release page
(`https://github.com/jnfisher/silvermere/releases/tag/v1.0.9`). Never push a tag.
