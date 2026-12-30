### Fixed

- System Info no longer shows a processor clock of "0 MHz" when Windows reports 0 (some virtual machines): the CPU page says "Not reported", the cores' table marks the clock as missing, and the Summary keeps the base clock and the load. On Windows 7 and 8, Options > Settings says that Follow Windows looks the same as Light ([#369](https://github.com/anefzaoui/mistercleaner/issues/369)).
