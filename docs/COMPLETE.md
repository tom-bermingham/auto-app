# Optional local inference for AUTO 2.5

The standard archive includes the native app and web client. The optional local package adds a separate inference worker and Qwen weights. Start it with **--ai local**. The existing packaging switch is **--complete**.

## Build a release archive

Run from the source root on the target machine. Use Python 3.9 or newer, Node.js and npm, and the Rust toolchain and native build requirements in the main README. On Windows, substitute `py -3` for `python3`.

    python3 scripts/package.py
    python3 scripts/package.py --complete

Each command builds the web client, embeds it in a Cargo release build, and writes a ZIP to `release/`. Complete downloads the runtime and the 2.74 GB GGUF at packaging time. The packager checks their byte counts and SHA-256 hashes against `scripts/complete.lock.json`. Packaging stops on any mismatch. It stores the model without recompression and writes a `SHA256SUMS` manifest inside the ZIP. Every build needs a new output path. Use `--out PATH.zip` to choose one.

Supported package targets are `macos-arm64`, `windows-x64`, `linux-x64` and `linux-arm64`. The native build follows the packaging machine. To package a different build, provide an existing executable with `--binary PATH --target TARGET`. This skips npm and Cargo. Target selection chooses the runtime and output filename. The caller supplies a binary compiled for that operating system and architecture.

## Offline packaging

Copy the executable, the unmodified runtime archive for your target and the GGUF to the packaging machine. The lock file lists the exact public URLs, lengths and hashes. Using both local payloads with `--binary` requires only Python's standard library, the packaging script, its lock file and the `docs` folder. For example, on Apple silicon run

    python3 scripts/package.py --complete --offline --binary target/release/auto --runtime-archive ~/Downloads/llama-b13368-bin-macos-arm64.tar.gz --model ~/Downloads/Qwen3.5-4B-Q4_K_M.gguf

On the native target, the packager invokes the verified worker with `--version` as a loader check. Linux archives use upstream Ubuntu CPU builds, Windows uses the CPU build, and macOS uses the Apple silicon build. When `--binary` is omitted, `--offline` also tells Cargo and npm to use their existing dependency caches.

## Launch and verify

1. Extract the entire ZIP into a directory you control. Keep `models` beside `auto` or `auto.exe`. The files in that folder belong to the installation. The separate data directory holds your projects.
2. Start `./auto` (on Windows, `.\auto.exe`). Open the model list. With the worker and correctly sized weights present, **Qwen 3.5 · 4B** should be available.
3. Ask a short free-form question, for example “Suggest a brief for tracking daily inventory.” The first local request verifies the full GGUF digest and loads the model. Check the model in the turn receipt. Exact evidence questions may use local rules without invoking the model.
4. To check the installation manifest, run `shasum -a 256 -c SHA256SUMS` on macOS or `sha256sum --check SHA256SUMS` on Linux from inside the extracted release. On Windows compare `Get-FileHash -Algorithm SHA256` output with each entry in `SHA256SUMS`.

AUTO permits one local inference at a time and unloads the worker after roughly five idle minutes. The local context is 4,096 tokens. Large messages may be rejected. A damaged or missing sidecar leaves deterministic project work available. Restore the complete `models` folder from a trusted package. The packager builds unsigned developer archives. Code signing, notarization and release testing on the actual target remain separate release steps.

## Third-party materials

- Qwen3.5-4B by Qwen, distributed as the Unsloth Q4_K_M GGUF, [model repository](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/tree/e87f176479d0855a907a41277aca2f8ee7a09523), Apache License 2.0. Complete includes the unmodified GGUF and `Apache-2.0.txt`.
- [llama.cpp build b13368](https://github.com/ggml-org/llama.cpp/releases/tag/b13368), copyright 2023–2026 The ggml authors, MIT license. Complete includes the server and its runtime libraries, with archive symlinks materialized as files for portability. See `llama.cpp-MIT.txt`.

The source tree contains both license texts under `docs/licenses/`.
