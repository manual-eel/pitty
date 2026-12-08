# pitty

## Install (macOS)

Requires Rust.

```sh
cargo install cargo-bundle
cargo bundle --release
cp -r target/release/bundle/osx/Pitty.app /Applications/
```

## Install (Linux)

Requires Rust. On Debian/Ubuntu:

```sh
sudo apt install pkg-config libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libfontconfig-dev libfreetype-dev libvulkan-dev
cargo install --path .
```

## Neovim plugin

Requires Neovim 0.12+.

```lua
vim.pack.add({ "https://github.com/manual-eel/pitty" })
require("pitty").setup()
```
