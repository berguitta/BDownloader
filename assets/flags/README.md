# Country flags

Flags shown next to the public IP address in the status bar.

- Source: [country-flag-icons](https://gitlab.com/catamphetamine/country-flag-icons)
  1.6.20, `3x2` set (simplified SVGs), unchanged.
- License: MIT, see [LICENSE](LICENSE).
- One file per ISO 3166-1 alpha-2 code (`CH.svg`). Region flags (`GB-SCT`, …)
  are left out: the IP lookup only gives countries.

The files are embedded into the binary at build time
(`crates/bd-app/build.rs`); nothing is loaded from the internet.
