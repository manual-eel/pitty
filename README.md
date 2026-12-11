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

[keys]                                     # unlisted actions keep their defaults
split_vertically = "alt-v"
focus_left = ["ctrl-h", "alt-h"]           # multiple binds for the same action
quit = []                                  # unbind
```

## Keybinds

`cmd` is the Super key on Linux.

| Key | Action | `[keys]` name |
| --- | --- | --- |
| `ctrl-space v` / `h` | Split vertically / horizontally | `split_vertically` / `split_horizontally` |
| `ctrl-h/j/k/l` | Move focus (including nvim splits) | `focus_left` / `focus_down` / `focus_up` / `focus_right` |
| `cmd-w` | Close pane | `close_pane` |
| `ctrl-space w` | New tab | `new_tab` |
| `cmd-k` / `cmd-j` | Next / previous tab | `next_tab` / `previous_tab` |
| `ctrl-space f` | Session picker | `session_picker` |
| `ctrl-space s` | Last session | `last_session` |
| `ctrl-space g` | Popup (`popup_command`) | `popup` |
| `ctrl-space [` | Scrollback | `scrollback` |
| `cmd-q` | Quit | `quit` |
