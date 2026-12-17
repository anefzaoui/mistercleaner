# Governance

How Mister Cleaner is run: who decides, how a change gets in, and how a release is made. It
describes what happens now, not a plan. When that changes, this file changes in the same pull
request.

## Roles

The roles are the same for one maintainer and for many teams; only the number of people in each
changes.

| Role | Who | What they do |
|---|---|---|
| Maintainers | @anefzaoui | Decide what the project does, merge pull requests, publish releases, handle security reports. |
| Code owners | [.github/CODEOWNERS](.github/CODEOWNERS) | Review and approve changes to the paths they own. In a monorepo, one team per area. |
| Contributors | Anyone | Report bugs, suggest ideas, send pull requests ([CONTRIBUTING.md](CONTRIBUTING.md)). |

Everyone who takes part follows the [Code of conduct](CODE_OF_CONDUCT.md).

A project that grows adds roles here rather than in people's heads: a release manager, a security
team, triagers who label and close issues, a steering group for decisions across teams. Each role
says who holds it and how someone joins or leaves it.

## How decisions are made

Proposals and discussion happen in the open: issues for bugs, discussions for ideas, pull
requests for concrete changes. What is planned, being built and done is in
[ROADMAP.md](ROADMAP.md).

The maintainers decide. With more than one, write here how: for example, one maintainer's approval
for a change in their own area, two for a change across areas, and a vote of all maintainers (a
simple majority, after a week for comments) for changes to this file, the licence or the project's
scope. A request that goes against the project's stated principles is declined, with the reason.

## How changes land

Every change, the maintainers' included, goes through a pull request:

1. CI runs the checks listed in [CONTRIBUTING.md](CONTRIBUTING.md#before-you-open-a-pull-request).
2. A maintainer or code owner reviews it against [REVIEW.md](REVIEW.md), read from the default
   branch, never from the pull request. A pull request that changes the review rules, the CI
   workflows or the tests gets the stricter review.
3. The change was run the way a user runs it, not only through its tests. The description says
   how (`Verified:`) and what wasn't (`Not verified:`).
4. It is merged as one commit, at the commit that was reviewed.

Code from outside contributors that touches the build, CI or tests is read line by line, and runs
only in CI or on an isolated test machine before it is merged.

## Releases

How a version is set and released: [RELEASING.md](RELEASING.md). Releases are built by CI from
the public source, never on a personal computer.

## Security

Security problems are reported privately, never in public, and a fix is released before the
details are made public: [SECURITY.md](SECURITY.md).

## AI-assisted development

AI coding assistants may write changes, under a person's direction. The person who opens the pull
request answers for it, and the same review and verification apply as to any other change. Commits
written this way say so in a `Co-Authored-By` line. The assistants' rules are in
[AGENTS.md](AGENTS.md).

## If a maintainer is unavailable

Write here what happens when a maintainer can't continue: who else can merge and release, who
holds the keys and accounts, and how a successor is chosen. A project with one maintainer says so
plainly, and that anyone may fork it under its licence.
