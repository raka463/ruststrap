# Third-Party Notices

ruststrap is distributed under the MIT License (see `Cargo.toml` / repository license).

## Slint

- **Component:** Slint UI toolkit (`slint` and `slint-build`) 1.19.x
- **Copyright:** SixtyFPS GmbH and contributors
- **Upstream:** https://slint.dev / https://github.com/slint-ui/slint
- **License:** `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`
- **Selected option:** Slint Royalty-free 2.0, with the required attribution: **UI powered by Slint**.
- **Notes:** Slint is used as a compiled native UI toolkit; no WebView2/Chromium runtime is bundled. The exact royalty-free terms and attribution requirements must be re-verified by the distributor before publishing a binary release. If those terms are not acceptable, the alternative is to comply with GPL-3.0-only for the combined work.
- Slint's own copyright and license notices remain in the upstream crate sources downloaded by Cargo.

## Other Rust dependencies

The remaining direct dependencies (`serde`, `serde_json`, `toml`, `tray-icon`, `winrt-toast-reborn`, `windows`) and the Windows resource compiler build dependency (`winres`) retain their respective upstream licenses. Cargo's dependency metadata and the repository `Cargo.lock` identify exact versions; consult each crate's `LICENSE` file in the Cargo registry for full terms.
