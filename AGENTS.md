# Start here

This is **Common**, a native Windows writing app in Rust: an essay editor, a commonplace book whose notes a local model rewords,
and dialogues with that model. This page is for the agent who goes on with it. It says only what you need before you begin.

1. Read [`docs/PROJECT.md`](docs/PROJECT.md) whole. It is the scope, the rules of the product, how it is built, and its traps.
2. Look through [`docs/TODO.md`](docs/TODO.md): what was decided, what is open, and what was turned down for good.
3. The first entries of [`docs/RESUME.md`](docs/RESUME.md) say what was done last.

**Nothing is half done.** The work up to 2026-12-21 is on the git branch `master`. What came later may be in no commit: look at
`git status` before any `stash`, `reset` or `clean`. Ask the person what they want next.
Known faults that could be a first task are in `docs/PROJECT.md` §11; the one that matters most is that a note whose rewording
failed is never tried again.

## This folder

It was made on 2026-12-21 as a clean copy of the project, to be moved anywhere. Nothing in it depends on where it stands.

- The whole git history is here, and in a repository on the person's GitHub account (`origin`). **It is public**, which they know
  and are fine with (2026-12-22): put nothing personal of theirs in a commit. Push only when asked.
- The job in `.github\workflows\ci.yml` runs on every push to `master` and fails at once: it runs `cargo xtask ci`, whose first step
  asks for code laid out by `cargo fmt` (`docs/PROJECT.md` §9). Put `[skip ci]` in a commit message to keep it from running.
- `testdata\real-books\` (two books for the trials) and `dist\Common.exe` (the build from before the videos) are here but not in
  git, so a clone lacks them.
- `target\` is not here: the first build makes it.
- **The installed app** is `%LOCALAPPDATA%\Programs\Common Desktop\Common.exe`, in the Start Menu as "Common" (`docs/PROJECT.md` §4).
  An older copy is in the folder `Common Book`, and the person may still start that one: ask before replacing or deleting anything
  in it.
- Some files have CRLF and some LF, and tests compare files byte for byte. `.gitattributes` keeps git from converting them: leave
  it in, and keep each file's line endings when you edit it.

## What the PC needs

- Windows 10 or 11, 64 bit, and about 100 GB free for a full build with tests and release.
- [rustup](https://rustup.rs). It fetches the right Rust by itself (`rust-toolchain.toml`).
- Visual Studio Build Tools with "Desktop development with C++" (the MSVC compiler and a Windows SDK).
- Python 3 for `all_tests.py` (no packages), and Git.
- The internet for the first build, which downloads the libraries in `Cargo.lock`.
- Only to use the app with its model: [Ollama](https://ollama.com) with `qwen3.5:9b`, `qwen3.5:4b` and `qwen3-embedding:0.6b`.
  Building and testing need none of these.

## See that it works

In PowerShell, from this folder:

```powershell
python tools\scripts\all_tests.py
```

It builds everything and runs every test: about 13 minutes for the first build on a fast PC (i7-14700F) and 60 GB in `target`, then
a minute or two for the tests. It should end with **passed 2527, failed 0, ignored 33**. If PowerShell refuses to run the `.ps1` scripts in `tools\scripts`, start them with
`powershell -ExecutionPolicy Bypass -File tools\scripts\cargo.ps1 "check --workspace --all-targets"`.

## What matters most

`docs/PROJECT.md` §3, §4, §10 and §12 have the reasons.

- **Never lose or change the person's words.** Never test on their real notes: set `CB_HOME` to an empty folder.
- **Build only through `tools\scripts\cargo.ps1`** or `all_tests.py`. They refuse while the person's game (`cs2`) runs. Wait then;
  do not go round it.
- **Never run `rustfmt` or `cargo fmt`**, never edit a migration that exists, never test one crate with `-p`.
- **Commit only when asked.** Never install over a running app. Stop only programs you started.
- Ask before restarting services, deleting anything of theirs, or downloading files.
- Run `cargo clean` when a round of work is done. The build folder once grew to 471 GB and filled the disk.

## How the person likes to work

- They are often short of tokens. Finish one thing, tested and installed, before beginning the next. Say in one line what a large
  run with many agents would cost, and ask first.
- Build a batch of changes with compile checks only, then run all the tests once.
- For anything new to look at, show rough pictures and let them choose before building it.
- They want calm, commercial-looking software: nothing on the page that was not asked for, and no "AI" decoration.
- If the local model cannot do something reliably, they want it left out, not patched around. Turned-down ideas stay turned down.
- Report plainly and briefly: what changed for them, what was not checked, and what they need to decide.

## If you run inside the Claude desktop app

Windows gives that app its own private view of `%APPDATA%` and `%LOCALAPPDATA%`. Your shell may therefore see an old or empty copy
of the person's library while their real one is fine. Do not conclude that notes are missing, and do not start the app from your
shell without `CB_HOME`: it would make such a private copy.
