Running the installer again now keeps what you added to Pensum's hooks — arguments such as `--news`,
extra fields and custom headers — across Claude Code, Codex and Antigravity, while still updating
the tokens and settings the installer manages.

When several hooks run at the same time, each piece of task news and each hook notice is now shown
once instead of repeating before the earlier run is recorded.

Run `sh deploy/install.sh put` from this release to get both fixes; your existing hook additions
stay in place.
