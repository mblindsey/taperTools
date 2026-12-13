# How TaperBench's VST2 support was written {#vst2-provenance}

TaperBench loads VST2 plugins (see [Plugins](process.md#plugins)). This
page says where that code comes from, because VST2 is a format whose
official kit (Steinberg's VST 2 SDK) can no longer be licensed, and
because the code was written by an AI model.

## No other project's code is in it {#no-other-code}

**TaperBench's VST2 support contains no source code from any other
project.** In particular:

- **Nothing from Steinberg's VST 2 SDK.** No SDK header or source file was
  copied, translated into Rust or adapted, and the SDK isn't a dependency.
- **Nothing from any other VST2 host, plugin framework or binding**: not
  from the `vst2-sys` or `vst` Rust crates, JUCE, DPF, LSP, Dragonfly,
  REAPER, Carla or any other.
- **No new dependency.** VST2 support uses only what TaperBench already
  used for VST3 and CLAP (`libloading` to open a library, and TaperBench's
  own plugin windows).

The code is two files, plus a VST2 side of the test plugin that only the
tests use:

| File | What it is |
|---|---|
| `crates/taper-core/src/plugins/vst2_abi.rs` | The interface: the numbers, memory layouts and function signatures a host and a plugin must share |
| `crates/taper-core/src/plugins/vst2.rs` | The host: finding, listing, loading, running and saving VST2 plugins, and showing their windows |
| `crates/test-plugin/src/vst2.rs` | A tiny gain plugin the tests load as VST2 |

## Who wrote it, and what "clean room" can and can't mean here {#clean-room}

The code was written for TaperBench in December 2026 by Claude, an AI
model made by Anthropic, at Michael B Lindsey's request, from public
descriptions of how VST2 behaves, and was then tested against real
plugins.

A classic clean-room implementation has two teams: one reads the original
and writes a description, and another, which has never seen the original,
writes code from that description. That can't be shown for an AI model:
it learned from a large amount of public code, which may include VST2
hosts and bindings, so nobody can prove it never saw them. What can be
done, and was, is to check the result: compare the code line by line with
other implementations and confirm that none of their code made it in.
That review is below, and the code is open for anyone to repeat it.

## What has to match, and what doesn't {#what-matches}

A VST2 plugin is a compiled library. It works with a host only if both
use exactly the same numbers and memory layout: request number 10 must
mean "here is the sample rate" to both, and the plugin's main structure
must have the same fields at the same byte offsets. So those **values**
are the same in every VST2 host and plugin; that's what makes them work
together, not copying. Everything else (the names, the comments, how the
code is organised, how it finds plugins, keeps them safe, saves their
settings and handles their windows) is TaperBench's own.

The names were chosen for TaperBench and are mostly plain words
(`ID_TAG`, `Transport`, `Edges`, `op::OPEN`, `op::SAMPLE_RATE`). Where
there's an obvious plain word for a thing, other implementations often
chose it too, so some names inevitably coincide (`SAMPLE_RATE`,
`BLOCK_SIZE`, the category names such as `MASTERING` and `RESTORATION`).

## The review {#review}

After the code was written, a separate review (by another Claude session
that hadn't written it) compared it with two openly licensed Rust
implementations of VST2: `vst2-sys` 0.2.0 (MIT OR Apache-2.0) and
`vst` 0.4.0 (MIT), looking for:

- **Copied or translated code**: none. No function, block or line of
  either crate, or of the SDK as those crates reproduce its names, is in
  TaperBench's code. The host is structured differently from the `vst`
  crate's host (TaperBench's plugin trait, its table of instances, its
  helper-process scan and its saved-settings format are its own).
- **Copied comments or wording**: none copied. The first draft's comments
  on the request numbers followed a common "index: …, ptr: …" annotation
  style; they were rewritten as plain sentences.
- **Names**: the first draft used about 30 names that match the SDK's or
  the crates' (the SDK's structure, flag and request names, and words such
  as "chunk" and "canDo"). They were renamed to TaperBench's own words; the
  ones left are the plain-word coincidences above.
- **Values**: every number and offset matches both crates, as it must (see
  below).

You're welcome to repeat the review: the two crates are on crates.io and
the files are listed above.

## The interface values {#values}

These are the values TaperBench uses, each checked against both crates
and against real plugins.

| What | Value |
|---|---|
| Identifier at the start of every plugin instance | the characters `VstP` as a big-endian number (`0x56737450`) |
| Interface version TaperBench reports | 2400 (2.4) |
| Entry points looked for | `VSTPluginMain`, then `main_macho` |
| Size of a plugin instance's structure (64-bit) | 192 bytes; its dispatcher at byte 8, counts at 40, feature bits at 56, delay at 80, plugin pointer at 96, ID at 112, replacing process at 120 |
| Feature bits used | 1 window, 16 replacing process, 32 settings as one block, 256 instrument |
| Requests to the plugin | 0 open, 1 close, 2 and 3 set and get program, 6, 7 and 8 parameter unit, value text and name, 10 sample rate, 11 block size, 12 on/off, 13 window size, 14 open window, 15 close window, 19 window idle, 23 and 24 get and set settings, 35 category, 45 name, 47 maker, 48 product, 71 and 72 start and stop processing |
| Requests from the plugin | 0 parameter changed, 1 version, 3 idle, 7 transport, 13 inputs/outputs changed, 15 resize window, 16 sample rate, 17 block size, 23 process level, 32 and 33 host maker and name, 34 host version, 37 capability question, 38 language, 42 update display, 43 and 44 edit start and end |
| Categories | 0 unknown, 1 effect, 2 instrument, 3 analysis, 4 mastering, 5 spatial, 6 room, 7 surround, 8 restoration, 9 offline, 10 shell, 11 generator |
| Process levels | 2 real time, 4 offline |

## Tested with real plugins {#tested}

Before release the code was run on Linux with real VST2 plugins built with
four different frameworks, installed from Debian's packages: DPF plugins
(`dpf-plugins-vst`), JUCE plugins (`iem-plugin-suite-vst`), LSP's own
(`lsp-plugins-vst`) and Dragonfly Reverb (`dragonfly-reverb-vst`).

- **Listing**: `taper plugins list` found 204 VST2 effects with the right
  names and makers; instruments were left out.
- **Parameters**: values and their text read correctly (DPF 3 Band EQ
  "0.000000 dB", an LSP gate "off" and "0.00 dB").
- **Sound**: DPF 3 Band EQ with its master at 0.25 gave exactly −12 dB;
  IEM ToolBox's gain at 0.5 gave about −13 dB, as its own display says. A
  chain of LSP Limiter and ToolBox came out exactly lined up with the
  input: the limiter reports its delay only after it has processed some
  audio, so TaperBench runs a short silent block first to learn it.
- **Windows**: the plugins' own windows opened at the right size (ToolBox,
  3 Band EQ, Dragonfly Room, LSP Limiter, which also resized itself), and
  moving a slider in one was picked up as an edit.
- **Settings**: saved and loaded again for all four.
- **What the plugins asked TaperBench**: the version, the transport, a
  change in inputs or delay, a window resize, the sample rate, the block
  size and the process level. None asked a capability question.

The automated tests use the test plugin's VST2 side (a gain with a
100-sample delay it reports late, like the LSP limiter) to check listing,
parameters, settings, processing and delay on every platform.

VST® is a registered trademark of Steinberg Media Technologies GmbH.
TaperBench uses the word only to say which plugin format it loads.
