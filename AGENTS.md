# Notes for AI agents

This is a CardputerZero app, made from the `gh0st-app` skill's Rust on SDK v1
starter. It must run on M5's stock firmware and on Gh0st OS.

- Keep the launch rules from the skill: no root, no passwordless sudo, no idle
  timers, no threads in the UI, and only the `network` permission.
- The helper is the same binary with `--serve`; the app talks to it over its
  stdout pipe and watches it with `cx.adopt` and `cx.watch`.
- Run on a PC: `printf 'wait 500\n' | cargo run -- --sim frames`.
- Test: `cargo test --all-targets`.
- Build: `cargo build --release --target aarch64-unknown-linux-musl`, then
  `./build-deb.sh`.
- Check the folder and the `.deb` with `skills/gh0st-app/tools/gh0st-app-check`.
