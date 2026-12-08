# pitty

## Install (macOS)

```sh
cargo install cargo-bundle
cargo bundle --release
cp -r target/release/bundle/osx/Pitty.app /Applications/
```

## Install (Linux)

```sh
sudo apt install pkg-config libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libfontconfig-dev libfreetype-dev libvulkan-dev
cargo install --path .
```

## Neovim plugin

Neovim 0.12+.

```lua
vim.pack.add({ "https://github.com/manual-eel/pitty" })
require("pitty").setup()
```

## Config

`~/.config/pitty/config.toml` 

```toml
shell = "/bin/zsh"                         
sessions_dir = "~/path/to/my/repositories" # where to fuzzy search for repos
popup_command = "lazygit"                  # command to run in ctrl-space-g popup 

[font]
family = "Menlo"                          
size = 14
```

## Keybinds

`cmd` is the Super key on Linux.

| Key | Action |
| --- | --- |
| `ctrl-space v` / `h` | Split right / down |
| `ctrl-h/j/k/l` | Move focus (passed through to nvim) |
| `cmd-w` | Close pane |
| `ctrl-space w` | New tab |
| `cmd-k` / `cmd-j` | Next / previous tab |
| `ctrl-space f` | Session picker |
| `ctrl-space s` | Last session |
| `ctrl-space g` | Popup (`popup_command`) |
| `ctrl-space [` | Scrollback in nvim (`q` quits, a yank copies and quits) |
| `cmd-c` / `cmd-v` | Copy / paste (also `ctrl-shift-c` / `ctrl-shift-v` on Linux) |
| `shift`+drag | Select text in apps that use the mouse |
| `cmd-q` | Quit |
