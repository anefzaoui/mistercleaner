### Changed

- System Info shows each volume's BitLocker state on its Storage page, and asks Windows for it only when that can't wake, reset or hang a drive: every drive is an internal SATA or NVMe one, awake and answering. Otherwise the row says why it wasn't asked ([#164](https://github.com/anefzaoui/mistercleaner/issues/164)).
