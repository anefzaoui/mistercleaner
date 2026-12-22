### Fixed

- Custom Clean never lists Mister Cleaner's own files (its settings and their copies, logs, crash reports, updates, its program), also when a link or a second name of a file leads to them, and temporary files that an interrupted save left in its data folder are removed at the next start. If it can't be sure where its own folders are, Analyze doesn't run and says why ([#48](https://github.com/anefzaoui/mistercleaner/issues/48)).
