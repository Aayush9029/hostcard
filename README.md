# Hostcard

<img src="assets/omarchy.png" width="520" alt="Hostcard on Omarchy with simulated light load">

<img src="assets/mac-mini.png" width="520" alt="Hostcard on Mac Mini with simulated heavy load">

```sh
cargo install --locked --git https://github.com/Aayush9029/hostcard
hostcard
```

For SSH logins, add this to `~/.zshrc` or `~/.bashrc`.

```sh
if [[ $- == *i* && -t 0 && -t 1 && -n ${SSH_TTY:-} &&
      -z ${TMUX:-} && ${HOSTCARD_TTY:-} != "$SSH_TTY" ]]; then
  export HOSTCARD_TTY="$SSH_TTY"
  hostcard
fi
```

**RDS** shows RAM disk usage for [RamDisk on macOS](https://aayush9029.github.io/RamDisk/) or a `tmpfs` mounted at `/tmp` on Linux.
