# pitty

## Install (macOS)

Requires Rust.

```sh
cargo install cargo-bundle
cargo bundle --release
cp -r target/release/bundle/osx/Pitty.app /Applications/
```

## Neovim plugin

Requires Neovim 0.12+.

```lua
vim.pack.add({ "https://github.com/manual-eel/pitty" })
require("pitty").setup()
```
