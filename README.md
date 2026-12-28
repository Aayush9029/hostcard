# Hostcard

```sh
cargo install --locked --git https://github.com/Aayush9029/hostcard
hostcard
```

For SSH logins, add this to `~/.zshrc` or `~/.bashrc`.

```sh
if [[ $- == *i* && -n ${SSH_TTY:-} && -t 1 ]]; then
  hostcard
fi
```

**RDS** shows RAM disk usage for [RamDisk on macOS](https://aayush9029.github.io/RamDisk/) or a `tmpfs` mounted at `/tmp` on Linux.

<img src="assets/omarchy.png" width="520" alt="Hostcard on Omarchy with simulated light load">

<img src="assets/mac-mini.png" width="520" alt="Hostcard on Mac Mini with simulated heavy load">
