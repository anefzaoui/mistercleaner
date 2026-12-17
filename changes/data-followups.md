### Fixed

- A Mister Cleaner folder in the profile that it can't trust (one made, or open to change, by a program not running as administrator: a profile copied back from a backup, an older test copy) no longer leaves it without settings on every start: it is set aside as `MisterCleaner.refused-1`, a new folder takes its place, nothing is taken from the old one, and the log says so ([#73](https://github.com/anefzaoui/mistercleaner/issues/73)).
