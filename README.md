# AUTO

**AUTO: a local canvas where your data and the steps that shape it sit side by side.**

Your data and the steps that shape it live in the same place. Every box shows what it holds right now, so you change something and watch what happens. Like a spreadsheet cell, each box is both a value and how it got there. Most automation tools keep the data out of sight in logs. AUTO keeps it on the canvas, keeps the last good value when a step fails, and lets you look back at earlier moments.

Things people use it for:
- **Coast & Weather:** set your comfort limits (temperature, wind, rain) and see which daytime hours on the Big Sur coast suit an outing, plus a two-sentence note on when to go.
- **Portfolio Pulse:** keep your holdings in a table, pull in live exchange rates, and see each holding's current value and share, with a short written summary.
- **Reading & Culture Radar:** take today's Hacker News front page, keep the top five stories by points, and get a calm daily reading list.

![Home on a clean installation](docs/screens/home.png)

## First launch on a Mac

1. Extract the whole ZIP into a new folder. Stop any older AUTO host with Control-C. Keep its files and data directory.
2. Have Apple Command Line Tools and Rust installed. Run **xcode-select --install** in Terminal if needed. The launcher uses [rustup](https://rustup.rs/) to select the compiler for this folder. A previous Rust 1.85 installation can stay in place when managed by rustup.
3. In Finder, right-click the extracted folder and choose **New Terminal at Folder**. Run the following command for a separate trial workspace.

~~~sh
bash "Launch AUTO.command" --data-dir "$HOME/AUTO-2.5-trial"
~~~

The first build needs internet access for Rust packages and takes several minutes. This ZIP includes the compiled editor. A source-only checkout also needs Node.js and npm. Keep the Terminal window open. Press Control-C to stop AUTO. Reuse the same command to reopen the trial. The launcher starts the existing compiled executable on later launches.

At the first terminal prompt, paste your OpenRouter key and press Return, or just press Return to work locally. Key entry is hidden. AUTO remembers your choice in that data directory. Use **Connect OpenRouter** on Home or by the message field to enter a key later in the running host’s terminal. On a host without a terminal, supply a key at launch. A key sets up access, and the first hosted question shows what would be shared.

## Other systems

| System | Start from the extracted directory |
| --- | --- |
| Linux x86-64 | Run **bash "Launch AUTO.command"**. The Linux executable is at **bin/linux-x64/auto**. If permissions were lost, restore them with **chmod +x bin/linux-x64/auto** first. |
| Windows x64 | Install Rust via rustup and Visual Studio Build Tools with Desktop development with C++. Open **Start AUTO.cmd** or run it from Command Prompt with a fresh data directory. |
| Linux arm64 | Install rustup, a C/C++ toolchain and the usual native build dependencies. Run **bash "Launch AUTO.command"** to build on the host. |

The executable is unsigned. This ZIP includes a native binary for Linux x86-64. Mac, Windows and Linux arm64 use source launchers. On macOS and Linux a local compile writes **target/release/auto**. On Windows it writes **target\release\auto.exe**. When rebuilding modified source use Cargo directly or move the compiled executable aside before opening the launcher.

## What to try

**River levels.** From Home, choose River levels. Click Stations and choose Use files. Select Gauge readings and choose Read next sample three times, letting Convert settle between readings. The samples live in AUTO. Each click supplies the next saved response. Convert changes centimetres to metres. The second sample contains the word “offline” for Mill Bridge. The red failure belongs to Convert. River feed still serves 0.92 m. The third reading updates it to 0.96 m. Drag the timeline back, or use the arrow beside Now. The warm ground and Back to now mark the earlier state.

![Mill Bridge during the failed reading](docs/screens/offline.png)

**Lease offers.** Drop **examples/leases.csv** onto Home. Use Filter rows, choose market, select NYC and Albany, and apply. Apply a second filter for status equal to active. Save the View and reopen it. The included IDs are 1, 2 and 3. To try conversational setup, start another project with that file, select Basic lookup and ask “Prepare current New York leases every weekday.” Choose The state. Check the included and held rows, choose Save as draft, then Review draft beside the timeline. A draft needs a separate decision before it changes the working project. The sample dates are fixed.

**Inventory check.** Open the sample, then choose Views and Stock check. Two source files show 29 counted and 31 received. Click a warehouse date to inspect the corresponding records. Use Warehouse receipts first, then Inventory counts. Review the discrepancy. A rejection keeps the last published file available. The data here is synthetic.

**Find your way back.** The red loop at the top left returns Home. Projects lists saved projects. Click a tool to select it and click again to open its result and settings. Its ⋯ menu holds View data, Turn off and Delete. Deleting a tool or archiving a project offers Undo. Select a tool, field or row before asking a question. Copy the browser address to share a project or View. A historical address carries the exact recorded position and viewing time. Access is checked on the receiving host. Loopback addresses work on the host computer.

## Assistant and search

Muse Ember 1.1 is the OpenRouter default for chat and new AI Prompt and AI Search tools. Chat uses medium reasoning and new tools use minimal. In chat it can look inside tools, files, recent runs and errors before it answers, and it can propose several changes at once. Nothing changes until you apply them. An existing tool keeps its own model. Basic lookup answers a few fixed questions without a model. The optional Qwen setup uses the instructions in [Local inference](docs/COMPLETE.md) and a separate launch with **--ai local**. Model files are excluded from this archive.

- Use **--ai off** for a session with model calls disabled.
- For an unattended host, pass **--openrouter-key-stdin** through a pipe, **--openrouter-key-file PATH** with a private file, or set **OPENROUTER_API_KEY** in the launching environment. A supplied key stays in process memory unless you request **--save-key**. On Unix give the key file mode 600. Keep secrets out of command arguments.
- A supplied file or input stream takes precedence over the environment, then the saved credential. An explicit off or local session overrides hosted startup. Restart the owner process to change launch options.
- Hosted assistance and web search can incur charges. Review the displayed data before sending it. Inspect each new remote tool’s settings and inputs before turning it on. Use synthetic files while evaluating the build.

## Existing projects and backups

For a clean evaluation, keep the separate trial directory above. The ordinary launcher without a directory argument uses AUTO’s existing default location. The first start can upgrade that store. Previously paused projects have timers, Fetch, publishing and AI boxes turned off. Review each affected tool before enabling it. Previously active tools can continue operating.

Back up the original store and its vault key before opening it with 2.5. For an offline copy, stop the original host and copy its whole data directory. Point 2.5 at the copy. Keep its working files private. Never run two active copies of a project that dispatches external requests. To return to the prior version, stop 2.5 and reopen the untouched data with its original program.

For an online backup use **auto backup DEST**. Preserve the original **master.key** separately in protected storage, or keep your externally supplied key. Restore into an empty directory using **auto restore BACKUP DEST**. Supply the matching key before starting the restored host. Inspect **auto resume --plan** before **auto resume --apply DIGEST**. The restore remains paused until resumed.

## Command line and headless use

Here **auto** means the native executable. Run each command with the same data directory via **--data-dir** or **AUTO_DATA_DIR**. The CLI connects to the owner while it is running. The first command below starts a foreground server. Use another terminal for the rest.

~~~sh
auto serve --headless
auto status
auto apps
auto project create river-levels --example river-levels
auto inspect river-levels
auto location river-levels
auto history river-levels
~~~

Use **auto --help** for supported subcommands. The API route index is **/api/v2/openapi.json**. Some administrative and compatibility endpoints remain available through CLI or API. Keep the default loopback listener for a local trial.

## Development

Use the pinned compiler in **scripts/rust-version** with rustup. The workspace declares a minimum of Rust 1.91. The package includes the editor build under **web/dist**. To rebuild everything including that editor, use Node.js 24 and run from the repository root.

~~~sh
npm --prefix web ci
npm --prefix web run build
npm --prefix web test
cargo test --workspace --locked --features auto-server/crash-tests --no-fail-fast
cargo build --release --locked -p auto-server
~~~

The [test record](docs/VALIDATION.md) lists reusable browser and host checks. The [engine](docs/engine.md), [history](docs/history.md), [access](docs/access.md) and [assistant](docs/ASSISTANT.md) guides cover the corresponding APIs. The previous benchmarks and model evaluation in **docs/results** are historical 2.3 evidence. Look in **docs/results/v25** for this build.
