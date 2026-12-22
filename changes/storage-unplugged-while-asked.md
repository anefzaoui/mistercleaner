### Fixed

- Unplugging a USB stick just as System Info's Storage page asks it something no longer stops the live reading, writing and busy values of the other drives: they go on, every 5 seconds until Mister Cleaner is started again, and another drive plugged in later is read with its volumes. The volumes of the unplugged stick stay unread until then, in another port too, and the page says so ([#170](https://github.com/anefzaoui/mistercleaner/issues/170)).
