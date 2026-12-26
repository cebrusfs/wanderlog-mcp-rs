# Contributing

Contributions are licensed under [Apache-2.0](LICENSE), as section 5 of the license states.
Only submit work you have the right to license that way, and include the license and attribution
required by any third-party code you add.

Before sending a change, run `mise run ci` (see [development](docs/development.md)). Tests must
use local mocks and synthetic data: never commit real cookies, trip keys or private itineraries.
Live tests against Wanderlog stay opt-in.

Commit author and committer addresses are public on GitHub. To use GitHub's private email
alias, copy your own noreply address from **GitHub → Settings → Emails** and run
`git config --local user.email "YOUR_GITHUB_NOREPLY_ADDRESS"` before committing.
Check both identities with `git log --format='%h %ae %ce' origin/main..HEAD` before pushing.
Changing the setting affects future commits only. Keep personal Site manifests, secrets,
database exports and configured deployment directories out of commits and downloads.
