//! `taper`: the TaperBench command-line interface.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

mod progress_line;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use progress_line::ProgressLine;
use taper_core::progress::Unit;

use taper_core::audio::{self, WriteOptions, AUDIO_EXTENSIONS};
use taper_core::checksum::{self, ChecksumKind, Status};
use taper_core::flac::{FlacOptions, VerifyOutcome};
use taper_core::infofile;
use taper_core::naming::{self, ShowDate, ShowName, YearStyle};
use taper_core::ops::{self, BreakShift, CmpResult, FixOptions, OutputSpec, SplitNames};
use taper_core::profile::{Profile, Store};
use taper_core::setlists::{self, Keys, Options as SetlistOptions};
use taper_core::tags::{self, TagSet, WriteMode};
use taper_core::timefmt::{format_length, parse_split_point};
use taper_core::util::{expand_inputs, natural_sort_paths};
use taper_core::{cue, torrent, OutputFormat, SECTOR_BYTES};

#[derive(Parser)]
#[command(
    name = "taper",
    version,
    about = "TaperBench: lossless audio utilities for live-music trading",
    long_about = "TaperBench combines the features of xACT, Trader's Little Helper and CD Wave in one \
                  cross-platform program (it is not affiliated with them). Folders given as inputs are expanded \
                  to the audio files inside them. Free software: this program is GPL-3.0-only (its source code is GPL-3.0-or-later; it \
                  includes LGPL-3.0-only parts). Run `taper licenses` for the notices of the code it includes."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show length, size and problems of audio files (like `shntool len`)
    Len {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Only show the total for the whole set (unlike `shntool len -t`, which hides the total)
        #[arg(short = 't', long, conflicts_with = "by_disc")]
        totals: bool,
        /// Show a subtotal per disc; names must say the disc, e.g. foobar2003-10-31d1t01
        #[arg(long)]
        by_disc: bool,
    },
    /// Show detailed properties of audio files (like `shntool info`), with what the recorder wrote
    /// (Broadcast WAV, iXML, timecode, marks) and whether a SHN has a seek table
    Info {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Convert audio files between WAV, AIFF, Wave64, CAF, AU, FLAC, WavPack, APE, SHN, TTA and ALAC, or to MP3, Ogg
    /// Vorbis, Opus and (on Mac and Windows) AAC for listening copies
    Convert(ConvertArgs),
    /// Encode to FLAC (same as `convert -f flac`)
    Encode(ConvertArgs),
    /// Decode to WAV (same as `convert -f wav`)
    Decode(ConvertArgs),
    /// Test the integrity of audio files: a full decode, checking the MD5 that FLAC, WavPack and APE
    /// files store (and FLAC's CRCs), and a SHN's seek table against its audio
    Test {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Files to check at the same time
        #[arg(short = 'j', long, default_value_t = default_jobs())]
        jobs: usize,
    },
    /// Create or verify checksum files (md5, ffp, st5, sfv)
    #[command(subcommand)]
    Checksum(ChecksumCmd),
    /// Join audio files into one (like `shntool join`)
    Join {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Output file name (default: joined.<format> next to the first input)
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        /// Pad CD audio to a sector boundary at the beginning instead of the end
        #[arg(long, conflicts_with = "no_pad")]
        pad_begin: bool,
        /// Do not pad CD audio with silence
        #[arg(long)]
        no_pad: bool,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Split one audio file at split points or by a cue sheet (like `shntool split`)
    Split(SplitArgs),
    /// Suggest split points in the gaps between songs, for you to check and
    /// then give to `taper split --points`. Copes with applause and crowd
    /// noise: a gap is where the band's bass drops out, or everything goes
    /// quiet, compared with the rest of the show.
    Gaps(GapsArgs),
    /// Compare the audio data of two files (like `shntool cmp`)
    Cmp { a: PathBuf, b: PathBuf },
    /// Write a project's splits as markers for another audio editor, to
    /// fine-tune them there: Adobe Audition, REAPER, Audacity, Pro Tools,
    /// MIDI markers (Logic Pro, Pro Tools, Cubase), a cue sheet or a CSV
    Markers {
        /// A TaperBench project (.ttproj)
        project: PathBuf,
        /// audition, reaper, audacity, protools, midi, cue or csv
        #[arg(short, long, default_value = "csv")]
        format: taper_core::markers::MarkerFormat,
        /// Write to this file instead of printing (needed for midi)
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
    /// Write a cue sheet for a set of CD-quality files (like `shntool cue`)
    Cue {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// One FILE entry per input (DAO-compatible) instead of one joined file
        #[arg(long)]
        per_file: bool,
        /// File name the joined cue sheet refers to
        #[arg(long, default_value = "joined.wav")]
        name: String,
        /// Write to this file instead of printing
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
    /// Trim digital silence from the start and/or end (like `shntool trim`)
    Trim {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Only trim the beginning
        #[arg(long, conflicts_with = "end_only")]
        begin_only: bool,
        /// Only trim the end
        #[arg(long)]
        end_only: bool,
        /// For CD audio, only remove whole silent sectors so no SBEs are created
        #[arg(long)]
        sector_aligned: bool,
        #[arg(long, default_value = "-trimmed", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Pad CD-quality files with silence to a sector boundary (like `shntool pad`)
    Pad {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Pad at the beginning instead of the end
        #[arg(long)]
        begin: bool,
        #[arg(long, default_value = "-padded", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Rewrite canonical WAV headers and drop extra RIFF chunks (like `shntool strip`)
    Strip {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, default_value = "-stripped", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Change sample rate and/or bit depth (dithered), e.g. 24/96 to 16/44.1
    Resample {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// New sample rate in Hz
        #[arg(short = 'r', long)]
        rate: Option<u32>,
        /// New sample format: 8, 16, 24 or 32 (integer bits), or 32f (32-bit float)
        #[arg(short = 'b', long)]
        bits: Option<ops::SampleFormat>,
        /// Dither for integer output: none, rpdf, tpdf or shaped (noise-shaped)
        #[arg(long, default_value = "tpdf")]
        dither: taper_core::dsp::Dither,
        #[arg(long, default_value = "-resampled", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Remove 50/15 µs pre-emphasis (CDs flagged PRE, some DATs)
    Deemph {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, default_value = "-deemph", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Measure or remove DC offset (a constant added to a channel by some recorders and transfers)
    Dc {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Only measure and print each channel's DC offset
        #[arg(long)]
        measure: bool,
        #[arg(long, default_value = "-dc", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Fill in clicks and damaged spots from the audio around them (Audacity's Repair method), or the problem
    /// sectors a rip log lists
    Repair {
        /// Audio files to repair at --at, or (with --log) nothing
        #[arg(required_unless_present = "log")]
        files: Vec<PathBuf>,
        /// Where to repair: a time (1:23.450, or m:ss:ff in CD frames), optionally +length in milliseconds
        /// (default 2). Repeat or separate with commas
        #[arg(long, value_delimiter = ',', required_unless_present = "log")]
        at: Vec<String>,
        /// Repair the suspicious and unreadable sectors a TaperBench rip log lists, into a Repaired folder beside it
        #[arg(long, conflicts_with_all = ["files", "at"])]
        log: Option<PathBuf>,
        #[arg(long, default_value = "-repaired", allow_hyphen_values = true)]
        suffix: String,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Fade in/out, EQ, normalize (LUFS / peak / true peak), dither, pick polywav channels
    Process(Box<ProcessArgs>),
    /// Render a show to finished tracks: an app project (.ttproj), or audio files and split points
    Render(Box<RenderArgs>),
    /// Measure loudness (LUFS), sample peak and true peak
    Levels {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Measure only these channels, e.g. 7,8 (count from 1)
        #[arg(short = 'c', long)]
        channels: Option<Chans>,
    },
    /// Find clipping: runs of 3+ full-scale samples, plus sample and true peak per channel.
    /// Exits with status 1 when any file clips.
    Clips {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Also list where each clip is (time, channel, length)
        #[arg(short, long)]
        list: bool,
    },
    /// List effect plugins (VST3, CLAP, VST2, and Audio Units on macOS) and their parameters (use them with `taper process --plugin`)
    #[command(subcommand)]
    Plugins(PluginsCmd),
    /// Work with polyphonic WAV files from multitrack recorders (ISO tracks)
    #[command(subcommand)]
    Polywav(PolywavCmd),
    /// Calculate ReplayGain 2.0 and write it to tags (album gain per folder)
    Replaygain {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Only print the values; don't write tags
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// Track gain only (removes album gain left by an earlier run)
        #[arg(long)]
        no_album: bool,
    },
    /// Rename files from their tags or position, e.g. --pattern "gd77-05-08d1t%n"
    Rename {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// %a artist, %b album, %t title, %n track, %d disc, %y date, %i position, %f current name
        #[arg(short = 'p', long)]
        pattern: String,
        /// Show the new names without renaming
        #[arg(short = 'n', long)]
        dry_run: bool,
    },
    /// Look for signs that lossless files were decoded from MP3 or other lossy audio
    LossyCheck {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Files to analyse at the same time
        #[arg(short = 'j', long, default_value_t = default_jobs())]
        jobs: usize,
    },
    /// Manage saved taper profiles (name, email, gear, API keys) for info files
    #[command(subcommand)]
    Profile(ProfileCmd),
    /// Look up a band's taper abbreviation (gd, ph, wsp...)
    Abbr {
        band: String,
        /// Ask the etree wiki's list, then the Live Music Archive, when the band isn't in your or the built-in list
        #[arg(long)]
        online: bool,
        /// Save this abbreviation for the band in your own list
        #[arg(long)]
        set: Option<String>,
    },
    /// Fetch a show's setlist from a band or fan site, or setlist.fm
    ///
    /// Sites for the artist are tried first (your own Songfish sources,
    /// then phish.net, jerrybase.com, allthings.umphreys.com, ...), then
    /// setlist.fm, then the track titles of the show's recording in the
    /// Live Music Archive. Sites whose robots.txt asks programs to stay
    /// away, or that answer with a bot check, aren't read; when nothing is
    /// found, the sites to look at in your browser are listed (the etree
    /// tracker's search among them). Setlists found are saved on this
    /// computer and used again. `--url` reads a show page instead, from any
    /// site. Your own sources are kept in setlist-sources.txt (see
    /// --sources).
    Setlist {
        /// The band
        #[arg(required_unless_present_any = ["url", "sources"])]
        artist: Option<String>,
        /// Show date, e.g. 1977-05-08
        #[arg(required_unless_present_any = ["url", "sources"])]
        date: Option<String>,
        /// Read a show page instead (any site; unknown sites are a best guess)
        #[arg(long, conflicts_with_all = ["artist", "date"])]
        url: Option<String>,
        /// Ask only this site (see --sources)
        #[arg(long)]
        source: Option<String>,
        /// Ask the site again even if a copy is saved on this computer
        #[arg(long)]
        refresh: bool,
        /// List the setlist sites TaperBench knows, and your own
        #[arg(long)]
        sources: bool,
        /// When the show isn't found, try the band's shows up to this many
        /// days before and after it (a guide to what they were playing)
        #[arg(long, value_name = "DAYS")]
        nearby: Option<u32>,
        #[arg(short = 'p', long)]
        profile: Option<String>,
    },
    /// Write an etree-style info .txt for a show folder
    Infofile(InfoArgs),
    /// Rename a show's files (and folder) to taper naming: gd1977-05-08d1t01.flac
    Name(NameArgs),
    /// Find or fix sector boundary errors (SBEs) in a set of CD-quality tracks
    Fix(FixArgs),
    /// Create, inspect and hash-check .torrent files
    #[command(subcommand)]
    Torrent(TorrentCmd),
    /// Show, write, copy or remove metadata tags
    #[command(subcommand)]
    Tags(TagsCmd),
    /// Add, check or remove Shorten seek tables (appended or .skt files)
    #[command(subcommand)]
    Skt(SktCmd),
    /// Add or remove TaperBench's right-click menus in Finder, Explorer or Linux file managers
    #[command(subcommand)]
    Integrate(IntegrateCmd),
    /// Rip a CD of live music (such as a traded CD-R) securely: every sector read twice, re-read where it differs
    Rip(RipArgs),
    /// Burn a show to an audio CD disc-at-once, exactly as planned (gaps, hidden audio before track 1, flags,
    /// CD-Text, write offset), then read it back and check every track
    Burn(BurnArgs),
    /// Copy shows off a data disc (CD-R, DVD, BD-R of .shn/.flac/... files), retrying unreadable
    /// sectors, then check the copies against the shows' .md5/.ffp/.st5/.sfv files; or write out the
    /// tracks of an audio CD image (BIN/CUE)
    Import(ImportArgs),
    /// Download a show from archive.org (an identifier or its link), checking every file against
    /// archive.org's MD5 (or its size, for a file archive.org lists no MD5 for); files already
    /// there and matching are kept
    Download(DownloadArgs),
    /// Make printable case inserts for a show as a PDF: CD front insert and tray card, DVD case
    /// wrap, cassette and DAT J-cards, with the band, date, venue and setlist from an info file and
    /// up to two pictures. Print at 100 % (actual size) and cut on the solid lines
    Insert(InsertArgs),
    /// Show TaperBench's license and the notices of the code it includes
    Licenses,
}

/// A channel list such as `1,2,5-8` (1-based on the command line, 0-based inside).
#[derive(Clone, Debug)]
struct Chans(Vec<usize>);

impl std::str::FromStr for Chans {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        taper_core::polywav::parse_channel_list(s).map(Chans)
    }
}

#[derive(Args)]
#[command(after_help = "The files are treated as one set in order: the fade in goes on the first file, \
the fade out on the last, and normalization uses one gain for the set unless --per-track. Files of one \
format are processed as one recording cut into tracks (EQ, resampling and plugins run across the joins); \
--per-track processes each file on its own.\n\n\
Examples:\n  taper process d1t*.flac --fade-in 3 --fade-out 8 --normalize lufs:-16 --true-peak -1\n  \
taper process show.wav --eq highpass:40 --eq low-shelf:120:-2 --eq peak:3k:-1.5:1.4 -b 16 --dither shaped\n  \
taper process SD_0001.wav --channels 7,8 -f flac -b 24\n  \
taper process show.wav --track 1,eq=low-shelf:200:+3 --track 2 --width 1.2\n  \
taper process aud.flac --recenter --recenter-bands --mono-bass 100\n  \
taper process --combine left.wav right.wav --track 1,pan=-0.8 --track 2,pan=0.8 -o show.wav\n\n\
Tracks: --track CH[,pan=P][,gain=DB][,eq=BAND]...[,mute][,solo][,invert][,mono] makes channel CH (from 1) a track \
with its own settings, mixed to stereo (or --mono). P is -1 (left) to 1 (right), or L, C, R, L30, R75. \
Without pan= a channel stays where it is. Channels without a --track are left out. \
--track 3+4 makes channels 3 and 4 one stereo track (its EQ on both sides, its pan a balance); \
mono averages them into one channel in the centre (on a one-channel track: centred). \
With --combine the inputs' channels are numbered one after another.")]
struct ProcessArgs {
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Fade in at the start of the first file, in seconds
    #[arg(long, default_value_t = 0.0)]
    fade_in: f64,
    /// Fade out at the end of the last file, in seconds
    #[arg(long, default_value_t = 0.0)]
    fade_out: f64,
    /// Fade shape: linear, sine or log
    #[arg(long, default_value = "sine")]
    fade_curve: taper_core::effects::FadeCurve,
    /// EQ band (repeatable): highpass:FREQ[:Q], lowpass:FREQ[:Q], low-shelf:FREQ:GAIN[:Q],
    /// high-shelf:FREQ:GAIN[:Q], peak:FREQ:GAIN[:Q]. FREQ may end in k
    #[arg(long, allow_hyphen_values = true)]
    eq: Vec<taper_core::effects::EqBand>,
    /// Normalize to lufs:-16 (integrated loudness), peak:-1 (dBFS) or tp:-1 (dBTP)
    #[arg(long, allow_hyphen_values = true)]
    normalize: Option<taper_core::effects::Normalize>,
    /// Normalize each file on its own (default: the set as one album)
    #[arg(long)]
    per_track: bool,
    /// True-peak ceiling in dBTP: the gain is lowered so peaks stay under it
    #[arg(long, allow_hyphen_values = true)]
    true_peak: Option<f64>,
    /// Extra gain in dB
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    gain: f64,
    /// Keep only these channels, e.g. 7,8 or 1-4 (count from 1)
    #[arg(short = 'c', long)]
    channels: Option<Chans>,
    /// A channel (or a stereo pair, CH+CH) as a track with its own pan, gain, EQ, mute, solo, polarity (repeatable; see below)
    #[arg(short = 't', long, allow_hyphen_values = true)]
    track: Vec<taper_core::effects::Track>,
    /// Mix to mono
    #[arg(long)]
    mono: bool,
    /// Effect plugin, VST3, CLAP, VST2 or Audio Unit (repeatable, in order): "NAME|PARAM=VALUE|..." with values 0-1; see `taper plugins`
    #[arg(long, allow_hyphen_values = true)]
    plugin: Vec<String>,
    /// Stereo width: 0 mono, 1 unchanged, 1.5 wider, up to 3
    #[arg(short = 'w', long)]
    width: Option<f64>,
    /// Recenter an off-center stereo image automatically; optionally how much, in percent (0-150, default 100)
    #[arg(long, value_name = "PERCENT", num_args = 0..=1, default_missing_value = "100")]
    recenter: Option<f64>,
    /// Seconds the recentering averages over: longer is steadier, shorter follows faster (0.1-30)
    #[arg(long, value_name = "SECS", default_value_t = 2.0, requires = "recenter")]
    recenter_response: f64,
    /// Recenter four frequency bands separately (below 150 Hz, to 1.2 kHz, to 5.5 kHz, above)
    #[arg(long, requires = "recenter")]
    recenter_bands: bool,
    /// With --recenter, make everything below this frequency mono, in Hz (20-500)
    #[arg(long, value_name = "HZ", requires = "recenter")]
    mono_bass: Option<f64>,
    /// Combine all inputs side by side into one output (e.g. two mono mic files into stereo)
    #[arg(long)]
    combine: bool,
    /// Output file for --combine (default: <first input>-mix next to it or in -d)
    #[arg(short = 'o', long, requires = "combine")]
    output: Option<PathBuf>,
    /// New sample rate in Hz
    #[arg(short = 'r', long)]
    rate: Option<u32>,
    /// New sample format: 8, 16, 24, 32 or 32f
    #[arg(short = 'b', long)]
    bits: Option<ops::SampleFormat>,
    /// Dither for integer output: none, rpdf, tpdf or shaped
    #[arg(long, default_value = "tpdf")]
    dither: taper_core::dsp::Dither,
    /// Measure and show the gain without writing anything
    #[arg(short = 'n', long)]
    dry_run: bool,
    #[arg(long, default_value = "-processed", allow_hyphen_values = true)]
    suffix: String,
    /// Don't copy tags to the output
    #[arg(long)]
    no_tags: bool,
    #[command(flatten)]
    out: OutArgs,
}

#[derive(Args)]
#[command(after_help = "Render does in one pass what the app's Render tab does: it joins the recording's files \
end to end (sample for sample, as a recorder split them at its file size limit), applies the processing, cuts the \
tracks at the splits and writes them, then their tags, checksum files, info file and a project file to open \
in the app later. The recording's own files are only read.\n\n\
With a project file, everything comes from the project as the app saved it; the options here change \
only what they name. With audio files, give the splits with --at, --points or --cue (none makes one track); \
the info file is written once --artist and --date are given. \
--start and --end trim the head and tail off the show (with a project, they replace its trims).\n\n\
Examples:\n  taper render \"1977-05-08 Grateful Dead.ttproj\"\n  \
taper render show.ttproj -f mp3 -d ~/Music/mp3s --no-project\n  \
taper render ZOOM0001.WAV ZOOM0001_002.WAV --at 4:12 9:30.500 --titles songs.txt --artist \"The Band\" --date 2024-05-04\n  \
taper render SD_0001.wav --channels 7,8 --cue show.cue -b 16 --dither shaped\n  \
taper render show.wav --at 4:12 9:30.500 --start 0:21.400 --end 118:02\n  \
taper render show.ttproj --tracks 3,7 --force\n  \
taper render show.ttproj --cover stage.heic --photos ticket.jpg rig.jpg\n  \
taper render show.ttproj --dry-run")]
struct RenderArgs {
    /// A project file (.ttproj) saved by the app, or the recording's audio files in play order
    #[arg(required = true)]
    inputs: Vec<PathBuf>,
    /// Audio files: put each file on its own track, played side by side (separate mics),
    /// instead of joining them end to end
    #[arg(long)]
    side_by_side: bool,
    /// Audio files: use only these channels, e.g. 7,8 (count from 1)
    #[arg(short = 'c', long)]
    channels: Option<Chans>,
    /// Audio files: where tracks start (m:ss, m:ss.ff or m:ss.nnn), after the first
    #[arg(long, group = "how", num_args = 1..)]
    at: Vec<String>,
    /// Audio files: a text file with one split point per line
    #[arg(short = 'p', long, group = "how")]
    points: Option<PathBuf>,
    /// Audio files: split by a cue sheet (its titles name the tracks)
    #[arg(long, group = "how")]
    cue: Option<PathBuf>,
    /// Trim the head: the show (and its first track) starts here (m:ss, m:ss.ff or m:ss.nnn)
    #[arg(long)]
    start: Option<String>,
    /// Trim the tail: the show (and its last track) ends here
    #[arg(long)]
    end: Option<String>,
    /// Cut out a set break, FROM-TO (e.g. 52:10-69:45): the track before ends at FROM and the
    /// next starts at TO (a split is added there). Repeat for more than one
    #[arg(long, value_name = "FROM-TO")]
    cut: Vec<String>,
    /// A text file with one track name per line (end a name with > for a segue); blank lines are
    /// skipped, and a line of just - leaves a track untitled
    #[arg(long)]
    titles: Option<PathBuf>,
    /// Track file names, as wildcards: {abbr} {date} {extra} {disc} {set} {track} {title} {artist}
    /// (default "{abbr}{date}{extra}{disc}{set}t{track}", which gives goose2026-11-04t01)
    #[arg(short = 'n', long)]
    names: Option<String>,
    /// The show folder's name, as wildcards (default "{abbr}{date}{extra}"; {format} adds flac16 or flac24).
    /// Not used with --dir, which names the folder itself
    #[arg(long)]
    folder: Option<String>,
    /// The band's abbreviation for file and folder names (default: your list, the built-in list, or initials)
    #[arg(long)]
    abbr: Option<String>,
    /// The Name extra: what goes after the date in file and folder names (early, late, a mic name)
    #[arg(long)]
    extra: Option<String>,
    /// Put set numbers in track names (s1t01), counting tracks from 01 in each set
    #[arg(long)]
    set_numbers: bool,
    /// The band or performer (for the tags, the info file and the folder name)
    #[arg(long)]
    artist: Option<String>,
    /// The show date, e.g. 1977-05-08
    #[arg(long)]
    date: Option<String>,
    /// Where the show was
    #[arg(long)]
    venue: Option<String>,
    /// The city and state or country
    #[arg(long)]
    city: Option<String>,
    /// Taper profile to fill in source, lineage and taper (default: the project's, or your default)
    #[arg(short = 'P', long)]
    profile: Option<String>,
    /// The show's cover photo (JPEG, HEIC, PNG or GIF): album art in every track, and written into the
    /// folder as <name>_cover.jpg, the picture archive.org shows next to its player
    #[arg(long)]
    cover: Option<PathBuf>,
    /// More photos from the show, written into the folder as <name>_photo01.jpg and on
    #[arg(long, num_args = 1..)]
    photos: Vec<PathBuf>,
    /// Don't write the cover and photos into the folder (the cover is still the tracks' album art)
    #[arg(long)]
    no_photos: bool,
    /// Keep photos full size (default: larger ones are shrunk to 1000 pixels, as the Live Music Archive asks)
    #[arg(long)]
    photos_full_size: bool,
    /// Keep where each photo was taken (its GPS position; default: removed)
    #[arg(long)]
    photos_keep_location: bool,
    /// Output folder, used as named (default: the project's, or a folder named by --folder next to the recording)
    #[arg(short = 'd', long)]
    dir: Option<PathBuf>,
    /// Output format: flac, wav, aiff, wv, ape, shn, tta, alac, or (for listening copies) mp3, ogg, opus, aac (Mac
    /// and Windows)
    #[arg(short = 'f', long)]
    format: Option<OutputFormat>,
    /// Sample format: 16, 24, 32 or 32f (default: as recorded)
    #[arg(short = 'b', long)]
    bits: Option<ops::SampleFormat>,
    /// Sample rate in Hz (default: as recorded)
    #[arg(short = 'r', long)]
    rate: Option<u32>,
    /// Dither when reducing bit depth: none, rpdf, tpdf or shaped
    #[arg(long)]
    dither: Option<taper_core::dsp::Dither>,
    /// FLAC compression level, 0 (fast) to 8 (small)
    #[arg(short = 'l', long, value_parser = clap::value_parser!(u32).range(0..=8))]
    flac_level: Option<u32>,
    /// MP3 mode: V0..V9 (VBR) or a CBR bitrate such as 320
    #[arg(long)]
    mp3: Option<taper_core::lossy::Mp3Mode>,
    /// Also write an .md5 checksum file
    #[arg(long)]
    md5: bool,
    /// Don't write an .ffp checksum file (FLAC)
    #[arg(long)]
    no_ffp: bool,
    /// Also write a cue sheet for the tracks
    #[arg(long)]
    write_cue: bool,
    /// Don't write the info file (from audio files, one is written only with --artist and --date)
    #[arg(long)]
    no_info: bool,
    /// Don't write tags
    #[arg(long)]
    no_tags: bool,
    /// Don't save a project file with the tracks
    #[arg(long)]
    no_project: bool,
    /// Replace files that already exist in the output folder
    #[arg(long)]
    force: bool,
    /// Write only these tracks, e.g. 5 or 2,5-7 (count from 1), named, numbered and tagged as in
    /// the whole show; the checksum files, cue sheet and info file cover the show's tracks in the folder
    #[arg(short = 't', long)]
    tracks: Option<TrackList>,
    /// Show what would be written, without writing anything
    #[arg(long)]
    dry_run: bool,
}

/// `taper render --tracks`: track numbers from 1, as 0-based indices.
#[derive(Clone)]
struct TrackList(Vec<usize>);

impl std::str::FromStr for TrackList {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        let mut out = Vec::new();
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let num = |v: &str| v.trim().parse::<usize>().map_err(|_| format!("bad track {part:?}"));
            let (a, b) = (num(a)?, num(b)?);
            // A show has at most 999 tracks (t001-t999).
            if a == 0 || b < a || b > 999 {
                return Err(format!("bad track range {part:?} (tracks count from 1)"));
            }
            out.extend((a..=b).map(|t| t - 1));
        }
        if out.is_empty() {
            return Err("no tracks given".into());
        }
        Ok(TrackList(out))
    }
}

#[derive(Subcommand)]
enum PluginsCmd {
    /// List installed effect plugins
    List {
        /// Also look in these folders or bundles
        #[arg(short = 'p', long)]
        path: Vec<PathBuf>,
    },
    /// Show a plugin's parameters, with IDs and current values
    Params {
        /// Plugin name, ID, or bundle path ending in .vst3, .clap or .vst (or a VST2 .dll/.so)
        plugin: String,
    },
    /// Show every folder searched for plugins: your own, then the standard ones
    Folders,
    /// Add a folder of your own to search for VST3, CLAP and VST2 plugins (kept in the settings)
    AddFolder {
        /// The folder
        folder: PathBuf,
    },
    /// Stop searching a folder you added
    RemoveFolder {
        /// The folder, as `taper plugins folders` shows it
        folder: PathBuf,
    },
}

#[derive(Subcommand)]
enum PolywavCmd {
    /// List the channels with their iXML track names and levels
    Info {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Write ISO tracks: every channel as a mono file, or chosen channels and pairs
    Split {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Mono files for these channels, e.g. 1,2,5-6 (default: all)
        #[arg(short = 'c', long)]
        channels: Option<Chans>,
        /// A stereo (or wider) file from these channels, e.g. --group 7,8 (repeatable)
        #[arg(short = 'g', long)]
        group: Vec<Chans>,
        #[command(flatten)]
        out: OutArgs,
    },
}

fn default_jobs() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2)
}

#[derive(Args, Clone)]
struct OutArgs {
    /// Output folder (default: next to each input)
    #[arg(short = 'd', long)]
    dir: Option<PathBuf>,
    /// Output format: wav, aiff, w64, caf, au, flac, wv, ape, shn, tta, alac, or (for listening copies) mp3, ogg,
    /// opus, aac (Mac and Windows, through the system's encoder)
    #[arg(short = 'f', long)]
    format: Option<OutputFormat>,
    /// FLAC compression level, 0 (fast) to 8 (small)
    #[arg(short = 'l', long, default_value_t = 8, value_parser = clap::value_parser!(u32).range(0..=8))]
    flac_level: u32,
    /// Skip FLAC's verify-while-encoding check
    #[arg(long)]
    no_verify: bool,
    /// Encoder threads per FLAC file
    #[arg(long, default_value_t = 1)]
    flac_threads: u32,
    /// WavPack mode: fast, normal, high or very-high
    #[arg(long, default_value = "high", value_parser = ["fast", "f", "normal", "n", "high", "h", "very-high", "veryhigh", "hh"], ignore_case = true)]
    wv_mode: String,
    /// WavPack extra processing, 0-6
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u8).range(0..=6))]
    wv_extra: u8,
    /// Monkey's Audio level: 1 fast, 2 normal, 3 high, 4 extra high, 5 insane
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u8).range(1..=5))]
    ape_level: u8,
    /// Write Shorten files without the seek table `shorten` appends by
    /// default (see `taper skt`)
    #[arg(long)]
    no_seek_table: bool,
    /// MP3 mode: V0..V9 (VBR) or a CBR bitrate such as 320
    #[arg(long, default_value = "V0")]
    mp3: taper_core::lossy::Mp3Mode,
    /// Ogg Vorbis quality, -1 to 10
    #[arg(long, default_value_t = 6.0, allow_hyphen_values = true)]
    vorbis_quality: f32,
    /// Opus bitrate in kbps
    #[arg(long, default_value_t = 160, value_parser = clap::value_parser!(u32).range(6..=510))]
    opus_kbps: u32,
    /// AAC bitrate in kbps: 96, 128, 160, 192 or (Mac only) 256; other
    /// values go down to the nearest of those
    #[arg(long, default_value_t = taper_core::aac::DEFAULT_KBPS, value_parser = clap::value_parser!(u32).range(96..=320))]
    aac_kbps: u32,
    /// Replace files that already exist
    #[arg(long)]
    force: bool,
    /// Recorder metadata (BWF bext, iXML, markers, timecode) to carry into
    /// the output: drop, flac (FLAC only; WAV keeps the canonical 44-byte
    /// header) or all (FLAC and Broadcast WAV)
    #[arg(long, default_value = "flac", value_name = "WHICH")]
    keep_meta: taper_core::bwf::KeepMeta,
    /// The PCM rate DSD (.dsf, .dff, .wsd) converts to: 88.2 or 176.4 (kHz;
    /// 96 or 192 for DSD at multiples of 48 kHz). Default: 88.2 for DSD64,
    /// 176.4 for DSD128 and up
    #[arg(long, value_name = "KHZ", value_parser = ["88.2", "88", "176.4", "176", "96", "192"])]
    dsd_rate: Option<String>,
}

impl OutArgs {
    fn spec(&self, default: OutputFormat) -> OutputSpec {
        use taper_core::wavpack::{WavpackMode, WavpackOptions};
        let mode = match self.wv_mode.to_ascii_lowercase().as_str() {
            "fast" | "f" => WavpackMode::Fast,
            "normal" | "n" => WavpackMode::Normal,
            "very-high" | "veryhigh" | "hh" => WavpackMode::VeryHigh,
            // "high" or "h": anything else was refused when reading the arguments.
            _ => WavpackMode::High,
        };
        OutputSpec {
            format: self.format.unwrap_or(default),
            dir: self.dir.clone(),
            write: WriteOptions {
                flac: FlacOptions { level: self.flac_level, verify: !self.no_verify, threads: self.flac_threads },
                wavpack: WavpackOptions { mode, extra: self.wv_extra },
                legacy: taper_core::legacy::LegacyOptions {
                    ape_level: self.ape_level,
                    shn_seek_table: !self.no_seek_table,
                },
                lossy: taper_core::lossy::LossyOptions {
                    mp3: self.mp3,
                    vorbis_quality: self.vorbis_quality.clamp(-1.0, 10.0),
                    opus_kbps: self.opus_kbps,
                    aac_kbps: self.aac_kbps,
                },
            },
            overwrite: self.force,
            keep_meta: self.keep_meta,
            source: taper_core::audio::SourceOptions {
                dsd: taper_core::dsd::DsdOptions {
                    rate: self.dsd_rate.as_deref().map(|r| match r {
                        "176.4" | "176" | "192" => 176400,
                        _ => 88200,
                    }),
                },
            },
        }
    }
}

#[derive(Args)]
struct ConvertArgs {
    #[arg(required = true)]
    files: Vec<PathBuf>,
    #[command(flatten)]
    out: OutArgs,
    /// Files to convert at the same time
    #[arg(short = 'j', long, default_value_t = default_jobs())]
    jobs: usize,
    /// Delete each source file after it converts successfully
    #[arg(long)]
    delete_source: bool,
    /// After encoding to FLAC, write an .ffp fingerprint file per output folder
    #[arg(long)]
    ffp: bool,
    /// After converting, write an .md5 file per output folder
    #[arg(long)]
    md5: bool,
    /// Don't copy tags and album art to the new files
    #[arg(long)]
    no_tags: bool,
}

#[derive(Args)]
struct SplitArgs {
    /// The audio file to split
    file: PathBuf,
    /// Text file with one split point per line (bytes, m:ss, m:ss.ff or m:ss.nnn)
    #[arg(short = 'p', long, group = "how")]
    points: Option<PathBuf>,
    /// Split points on the command line: m:ss.nnn (milliseconds, 0:10.500 is 10.5 s), m:ss.ff (CD
    /// frames of 1/75 s, CD audio only: 0:10.50 is 10 s and 50 frames), or a bare number of bytes
    #[arg(long, group = "how", num_args = 1..)]
    at: Vec<String>,
    /// Split by a cue sheet (track titles are used for names with %t)
    #[arg(short = 'c', long, group = "how")]
    cue: Option<PathBuf>,
    /// Split every N minutes
    #[arg(long, group = "how")]
    every: Option<f64>,
    /// Output name pattern: %n number, %t title, %p performer
    #[arg(short = 'n', long)]
    names: Option<String>,
    /// Text file with one track name per line (used for %t); blank lines are skipped, and a line of
    /// just - leaves a track untitled
    #[arg(long)]
    titles: Option<PathBuf>,
    #[command(flatten)]
    out: OutArgs,
}

#[derive(Args)]
struct GapsArgs {
    file: PathBuf,
    /// 1 (only the clearest gaps) to 10 (the slightest dip in the music)
    #[arg(short, long, default_value_t = taper_core::silence::DEFAULT_SENSITIVITY)]
    sensitivity: f64,
    /// Shortest gap between songs, in seconds
    #[arg(long, default_value_t = taper_core::silence::GapSettings::default().min_gap_secs)]
    min_gap: f64,
    /// Shortest track a split may make, in seconds
    #[arg(long, default_value_t = taper_core::silence::GapSettings::default().min_track_secs)]
    min_track: f64,
    /// Songs on the setlist: suggest at most one fewer splits, the clearest gaps
    #[arg(long)]
    songs: Option<usize>,
    /// Don't put splits on CD frames (1/75 s)
    #[arg(long)]
    no_snap: bool,
    /// Write the split points to this file (for `taper split --points`) instead of printing them
    #[arg(short, long)]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct FixArgs {
    /// Tracks in play order
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Only report which files have SBEs
    #[arg(long)]
    check: bool,
    /// Move each track break forward to the next sector boundary (shntool fix -f)
    #[arg(long, conflicts_with = "nearest")]
    forward: bool,
    /// Move each track break to the nearest sector boundary (shntool fix -u)
    #[arg(long)]
    nearest: bool,
    /// Do not pad the last track with silence
    #[arg(long)]
    no_pad: bool,
    /// Suffix for output names (default: -fixed, as shntool names them,
    /// unless --dir is given). The originals are never replaced, even
    /// with --force.
    #[arg(long, allow_hyphen_values = true)]
    suffix: Option<String>,
    /// Also write tracks that need no change
    #[arg(long)]
    all: bool,
    #[command(flatten)]
    out: OutArgs,
}

#[derive(Subcommand)]
enum ChecksumCmd {
    /// Create a checksum file
    Create {
        /// md5, ffp, st5 or sfv
        #[arg(short = 't', long = "type")]
        kind: ChecksumKind,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Output file (default: <folder name>.<type> in the first file's folder)
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        /// Include files in subfolders when a folder is given
        #[arg(short = 'r', long)]
        recursive: bool,
        #[arg(long)]
        force: bool,
    },
    /// Verify one or more checksum files
    Verify {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

#[derive(Args)]
struct DownloadArgs {
    /// The item's identifier (gd1977-05-08.sbd.miller.flac16) or its archive.org link
    item: String,
    /// The folder to make the show folder (named after the identifier) in
    #[arg(long)]
    to: PathBuf,
    /// Every file, including the MP3s and other copies archive.org made; default: the uploader's files only
    #[arg(long)]
    all: bool,
    /// List the files and exit
    #[arg(long)]
    list: bool,
}

#[derive(Args)]
struct InsertArgs {
    /// The show's info file (.txt): its first lines are the band, date, venue and city, and its
    /// track lines the setlist
    info: PathBuf,
    /// What to print, comma-separated: cd (front insert and tray card), cd-front, cd-tray, dvd,
    /// cassette, dat
    #[arg(short = 'k', long, value_delimiter = ',', default_value = "cd")]
    kind: Vec<String>,
    /// The front picture (album art or a show photo): JPEG, PNG or GIF
    #[arg(long)]
    picture: Option<PathBuf>,
    /// A second picture, for the back (tray card, DVD back, J-card flap)
    #[arg(long)]
    picture2: Option<PathBuf>,
    /// Paper size: letter or a4
    #[arg(long, default_value = "letter")]
    paper: String,
    /// Use this band name instead of the info file's
    #[arg(long)]
    artist: Option<String>,
    /// Use this date instead of the info file's
    #[arg(long)]
    date: Option<String>,
    /// Use this venue instead of the info file's
    #[arg(long)]
    venue: Option<String>,
    /// Use this city instead of the info file's
    #[arg(long)]
    city: Option<String>,
    /// The PDF to write (default: the info file's name with -inserts.pdf)
    #[arg(short = 'o', long)]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct ImportArgs {
    /// The disc (its folder, such as /Volumes/NAME, /media/you/NAME or E:\), or an audio CD image's
    /// .cue sheet (BIN/CUE) to write its tracks out. Default: the one data disc mounted now
    source: Option<PathBuf>,
    /// For a CD image: the format of the tracks
    #[arg(short = 'f', long, default_value = "flac")]
    format: OutputFormat,
    /// The folder to make the show folders in
    #[arg(long, required_unless_present = "list")]
    to: Option<PathBuf>,
    /// List the mounted data discs and the shows on SOURCE, then exit
    #[arg(long)]
    list: bool,
    /// Only this show (repeat for several); default: every show on the disc
    #[arg(long = "show")]
    shows: Vec<String>,
    /// Times an unreadable block, then each of its sectors, is read again
    #[arg(long, default_value_t = 4)]
    retries: u32,
    /// Unreadable sectors in one file before the rest of it is given up on
    #[arg(long, default_value_t = 256)]
    max_bad_sectors: u32,
    /// Don't check the copies against their checksum files
    #[arg(long)]
    no_verify: bool,
    /// Don't rename files found by their checksum back to the names their checksum file lists
    #[arg(long)]
    keep_names: bool,
}

#[derive(Args)]
#[command(mut_arg("dir", |a| a.help("Folder to make the disc's folder in (default: the current folder)")))]
struct RipArgs {
    /// List the CD drives and exit
    #[arg(long)]
    list: bool,
    /// The drive: /dev/sr0 (Linux), /dev/rdisk4 (macOS), D: (Windows). Default: the first one found
    #[arg(long)]
    drive: Option<String>,
    /// The drive's read offset correction in samples, from published lists of drive offsets. Saved for next time
    #[arg(long, allow_hyphen_values = true)]
    offset: Option<i32>,
    /// Find the drive's read offset from a reference rip: a track of the disc in the drive, already ripped bit for
    /// bit with the right offset (by TaperBench or EAC). Saves the offset and exits
    #[arg(long, value_name = "TRACK_FILE")]
    find_offset: Option<PathBuf>,
    /// Test the drive with the disc in it (C2 error pointers, accurate stream, cache, overread) and exit
    #[arg(long)]
    test_drive: bool,
    /// Check that rip logs are unchanged since TaperBench wrote them, and exit
    #[arg(long, value_name = "LOG", num_args = 1..)]
    check_log: Vec<PathBuf>,
    /// Read once instead of twice (faster, but nothing checks the result)
    #[arg(long)]
    burst: bool,
    /// How hard to work on sectors whose reads disagree: normal (3 identical reads, up to 20 re-reads), high (5,
    /// 40) or highest (8, 82)
    #[arg(long, value_enum, default_value_t = RecoveryArg::Normal)]
    recovery: RecoveryArg,
    /// Most re-reads of a stretch whose reads disagree (default: as --recovery says)
    #[arg(long)]
    max_rereads: Option<u32>,
    /// Don't read into the lead-out, even where the offset correction needs it
    #[arg(long)]
    no_overread: bool,
    /// Don't use the drive's C2 error pointers (for a drive whose C2 flags are unreliable)
    #[arg(long)]
    no_c2: bool,
    /// Read speed, e.g. 4 for 4x (default: as fast as the drive goes, 4x for CD-RW). Slower helps worn discs
    #[arg(long)]
    speed: Option<u16>,
    /// Don't slow the drive down where a stretch keeps reading differently
    #[arg(long)]
    no_slow_down: bool,
    /// Rip the whole disc to one file (a disc image) with a cue sheet marking the tracks, instead of a file per track
    #[arg(long, conflicts_with = "tracks")]
    image: bool,
    /// Remove pre-emphasis from tracks flagged with it (default: keep them as on the disc)
    #[arg(long)]
    deemphasize: bool,
    /// Only these tracks, e.g. 1,3-5
    #[arg(long, value_delimiter = ',')]
    tracks: Vec<String>,
    #[command(flatten)]
    out: OutArgs,
}

#[derive(Args)]
struct BurnArgs {
    /// A cue sheet (gaps, hidden audio, flags and CD-Text as it says), or audio files in track order (CD quality:
    /// 16-bit, 44.1 kHz stereo). SBE marks in files are kept seamless
    #[arg(required_unless_present = "list")]
    inputs: Vec<PathBuf>,
    /// List the CD writers and exit
    #[arg(long)]
    list: bool,
    /// The burner: /dev/sr0 (Linux), as --list shows (macOS), D: (Windows). Default: the first one found
    #[arg(long)]
    drive: Option<String>,
    /// Write speed, e.g. 8 for 8x (default: as the drive chooses)
    #[arg(long)]
    speed: Option<u16>,
    /// Go through the whole burn with the laser off, to check the drive and disc (not on Windows)
    #[arg(long)]
    simulate: bool,
    /// Blank a used CD-RW first (only its table of contents; see --blank-full)
    #[arg(long)]
    blank: bool,
    /// Blank a used CD-RW first, all of it (slower)
    #[arg(long, conflicts_with = "blank")]
    blank_full: bool,
    /// The burner's write offset correction in samples, as a verify finds it. Saved for next time
    #[arg(long, allow_hyphen_values = true)]
    write_offset: Option<i32>,
    /// Don't read the disc back to check it
    #[arg(long)]
    no_verify: bool,
    /// Don't write CD-Text (the names from the cue sheet or the files' tags)
    #[arg(long)]
    no_cd_text: bool,
    /// Plan the disc, print its layout and exit without burning
    #[arg(long)]
    dry_run: bool,
    /// Also write the burn log to this file
    #[arg(long)]
    log: Option<PathBuf>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum RecoveryArg {
    Normal,
    High,
    Highest,
}

impl From<RecoveryArg> for taper_core::rip::Recovery {
    fn from(r: RecoveryArg) -> Self {
        match r {
            RecoveryArg::Normal => Self::Normal,
            RecoveryArg::High => Self::High,
            RecoveryArg::Highest => Self::Highest,
        }
    }
}

#[derive(Subcommand)]
enum IntegrateCmd {
    /// Add the menus (for your user only). They start the desktop app on the chosen files
    Install {
        /// The desktop app (default: next to this program, or TaperBench.app in Applications)
        #[arg(long)]
        app: Option<PathBuf>,
    },
    /// Remove the menus again
    Uninstall,
    /// Say whether the menus are installed, and list their items
    Status,
}

#[derive(Subcommand)]
enum SktCmd {
    /// Make seek tables, replacing any that are there (like `shorten -k` or `-s`)
    Add {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Write name.skt beside each file instead of appending the table
        #[arg(long)]
        skt: bool,
    },
    /// Check that each file's seek table matches its audio
    Check {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Remove appended tables and .skt files (like `shorten -e`)
    Remove {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

#[derive(Subcommand)]
enum TorrentCmd {
    /// Create a .torrent for a file or folder
    Create {
        path: PathBuf,
        /// Tracker announce URL (repeat for backups)
        #[arg(short = 't', long = "tracker")]
        trackers: Vec<String>,
        #[arg(long)]
        private: bool,
        #[arg(long)]
        comment: Option<String>,
        /// Value for the info "source" field (some private trackers require one)
        #[arg(long)]
        source: Option<String>,
        /// Piece size in KiB (power of two; default picks one)
        #[arg(long)]
        piece_size: Option<u64>,
        /// Output file (default: <name>.torrent next to the path)
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
    /// Show what a .torrent contains
    Info { file: PathBuf },
    /// Hash-check local files against a .torrent
    Verify {
        /// The .torrent file
        file: PathBuf,
        /// Folder that contains the torrent's data (default: the .torrent's folder)
        #[arg(long)]
        data: Option<PathBuf>,
    },
}

/// The saved settings ([`Store::load`]), saying on stderr if archive.org
/// keys were found in them in plain text (and removed).
fn load_store() -> taper_core::Result<Store> {
    let mut store = Store::load()?;
    if let Some(w) = store.warning.take() {
        eprintln!("warning: {w}");
    }
    Ok(store)
}

fn main() -> ExitCode {
    // Started by the plugin scanner to look at one plugin in isolation.
    // (It ends the process itself and never returns.)
    taper_core::plugins::run_scan_child();
    let cli = Cli::parse();
    let code = match run(cli.cmd) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("taper: {e:#}");
            2
        }
    };
    // Some plugins crash in their own clean-up code when a program quits
    // normally. Everything is written by now, so skip it.
    if taper_core::plugins::any_loaded() {
        taper_core::plugins::exit_now(code);
    }
    ExitCode::from(code as u8)
}

/// "1,3-5" to track numbers.
fn track_list(items: &[String]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for it in items {
        let it = it.trim();
        let (a, b) = it.split_once('-').unwrap_or((it, it));
        let (a, b): (u8, u8) = (a.trim().parse()?, b.trim().parse()?);
        if a == 0 || b < a {
            bail!("{it}: not a track or range of tracks");
        }
        out.extend(a..=b);
    }
    Ok(out)
}

fn rip_cmd(a: RipArgs) -> Result<bool> {
    use taper_core::rip::{self, LogCheck, Progress, ReadOptions, Recovery, RipOptions};
    if !a.check_log.is_empty() {
        let mut all = true;
        for p in &a.check_log {
            let text = std::fs::read(p).map_err(|e| anyhow!("{}: {e}", p.display()))?;
            let (ok, what) = match rip::check_log(&String::from_utf8_lossy(&text)) {
                LogCheck::Unchanged => (true, "OK       unchanged since TaperBench wrote it"),
                LogCheck::Changed => (false, "CHANGED  edited or damaged after the rip"),
                LogCheck::NoChecksum => {
                    (false, "NO CHECKSUM  not a TaperBench rip log, or made before logs had a checksum")
                }
            };
            println!("{what}: {}", p.display());
            all &= ok;
        }
        return Ok(all);
    }
    let drives = rip::drives();
    if a.list {
        if drives.is_empty() {
            println!(
                "No CD drives found{}.",
                if cfg!(target_os = "macos") { " (on a Mac, only drives with a disc in them show)" } else { "" }
            );
        }
        for d in &drives {
            println!("{:<14} {}", d.path, d.name);
        }
        return Ok(true);
    }
    let path = match a.drive.clone().or_else(|| drives.first().map(|d| d.path.clone())) {
        Some(p) => p,
        None => bail!("no CD drive found (name one with --drive)"),
    };
    let mut drive = rip::open(&path)?;
    let name = drive.name();
    let mut store = load_store()?;
    let recovery = Recovery::from(a.recovery);
    let read = ReadOptions {
        secure: !a.burst,
        max_rereads: a.max_rereads.unwrap_or(recovery.max_rereads()),
        agree: recovery.agree(),
        c2: !a.no_c2,
        overread: !a.no_overread,
        slow_down: !a.no_slow_down,
        ..Default::default()
    };
    if a.test_drive {
        eprintln!("Testing {name} (about a minute)...");
        for l in rip::test_drive(drive.as_mut(), &read)?.lines() {
            println!("{l}");
        }
        return Ok(true);
    }
    if let Some(reference) = &a.find_offset {
        eprintln!("Looking for {} on the disc...", reference.display());
        let m = rip::find_offset_from_file(drive.as_mut(), reference)?;
        println!("Read offset of {name}: {:+} samples (found on track {})", m.offset, m.track);
        store.drive_offsets.insert(name.clone(), m.offset);
        store.save()?;
        println!("Saved: rips with this drive use it from now on.");
        return Ok(true);
    }
    let mut line = ProgressLine::new();
    let mut progress = |p: Progress| match p {
        Progress::Stage(s) => line.stage(&s),
        Progress::Sectors(d, t) => line.update(Unit::Sectors, d, t),
        Progress::Note(n) => line.note(&format!("  {n}")),
    };
    let offset = match a.offset {
        Some(o) => {
            if store.drive_offsets.get(&name) != Some(&o) {
                store.drive_offsets.insert(name.clone(), o);
                store.save()?;
            }
            o
        }
        None => store.drive_offsets.get(&name).copied().unwrap_or_else(|| {
            eprintln!(
                "note: the read offset of {name} isn't set, so the rip isn't offset-corrected. That is \
                 inaudible, but rips from other drives will differ by a few samples. Set it once with --offset N."
            );
            0
        }),
    };
    let dtoc = drive.read_toc()?;
    let emph = dtoc.emphasized();
    if !emph.is_empty() && !a.deemphasize {
        eprintln!(
            "note: tracks {emph:?} were recorded with pre-emphasis. They are kept as on the disc (flagged in the cue \
             sheet); add --deemphasize to remove it."
        );
    }
    let opts = RipOptions {
        offset,
        read,
        spec: a.out.spec(OutputFormat::Flac),
        dir: a.out.dir.clone().unwrap_or_else(|| PathBuf::from(".")),
        info: None,
        tracks: track_list(&a.tracks)?,
        deemphasize: a.deemphasize,
        speed: a.speed,
        image: a.image,
    };
    let report = rip::rip(drive.as_mut(), &opts, &mut progress, &|| false)?;
    println!("{}", report.log_text);
    println!("Tracks, log and cue sheet in {}", report.folder.display());
    Ok(report.ok)
}

/// `taper repair --log`: the problem sectors of a rip log.
fn repair_log_cmd(log: &Path) -> Result<bool> {
    use taper_core::repair::{self, SpotResult};
    let done = repair::repair_rip(log)?;
    if done.is_empty() {
        println!("The log lists no suspicious or unreadable sectors: nothing to repair.");
        return Ok(true);
    }
    let mut all = true;
    for f in &done {
        let rate = taper_core::audio::open(&f.output).map(|r| r.format().sample_rate).unwrap_or(44100);
        for s in &f.spots {
            match s {
                SpotResult::Repaired(s) => {
                    println!("repaired  {}  {}", f.input.display(), repair::describe_spot(s, rate))
                }
                SpotResult::TooLong(s) => {
                    all = false;
                    println!(
                        "TOO LONG  {}  {}: left as it is; listen there",
                        f.input.display(),
                        repair::describe_spot(s, rate)
                    );
                }
            }
        }
    }
    println!("Repaired copies in {}", done[0].output.parent().unwrap_or(Path::new(".")).display());
    Ok(all)
}

fn burn_cmd(a: BurnArgs) -> Result<bool> {
    use taper_core::burn::{self, BurnOptions, WriteOptions};
    use taper_core::rip::{self, Progress};
    let burners = burn::burners();
    if a.list {
        if burners.is_empty() {
            println!("No CD writers found.");
        }
        for b in &burners {
            println!("{:<14} {}", b.path, b.name);
        }
        return Ok(true);
    }
    let plan = burn::plan(&a.inputs)?;
    let problems = plan.problems();
    if a.dry_run || !problems.is_empty() {
        println!("{}", plan.describe());
        for p in &problems {
            eprintln!("error: {p}");
        }
        return Ok(problems.is_empty());
    }
    let path = match a.drive.clone().or_else(|| burners.first().map(|d| d.path.clone())) {
        Some(p) => p,
        None => bail!("no CD writer found (name one with --drive)"),
    };
    // The read offset (for verifying) is kept by the drive's name as the
    // ripper sees it, where it can open the drive by the same path.
    let reader_name = rip::open(&path).ok().map(|d| d.name());
    let mut burner = burn::open(&path)?;
    let name = burner.name();
    let mut store = load_store()?;
    let write_offset = match a.write_offset {
        Some(o) => {
            if store.write_offsets.get(&name) != Some(&o) {
                store.write_offsets.insert(name.clone(), o);
                store.save()?;
            }
            o
        }
        None => store.write_offsets.get(&name).copied().unwrap_or(0),
    };
    let read_offset = reader_name
        .as_ref()
        .and_then(|n| store.drive_offsets.get(n))
        .or_else(|| store.drive_offsets.get(&name))
        .copied();
    if read_offset.is_none() && !a.no_verify {
        eprintln!(
            "note: the read offset of {name} isn't set (taper rip --offset N), so verifying assumes 0 and \
             can't work out the write offset."
        );
    }
    let opts = BurnOptions {
        write: WriteOptions { speed: a.speed, simulate: a.simulate, cd_text: !a.no_cd_text },
        write_offset,
        blank: if a.blank {
            Some(true)
        } else if a.blank_full {
            Some(false)
        } else {
            None
        },
        verify: !a.no_verify,
        read_offset,
    };
    // One line per stage, its progress rewritten in place.
    let mut line = ProgressLine::new();
    let mut progress = |p: Progress| match p {
        Progress::Stage(s) => line.stage(&s),
        Progress::Sectors(d, t) => line.update(Unit::Sectors, d, t),
        Progress::Note(n) => line.note(&format!("  {n}")),
    };
    let report = burn::burn(burner.as_mut(), &plan, &opts, &mut progress, &|| false);
    line.finish();
    let report = report?;
    println!("{}", report.log_text);
    if let Some(p) = &a.log {
        std::fs::write(p, &report.log_text).map_err(|e| anyhow!("{}: {e}", p.display()))?;
    }
    if let Some(w) = report.verify.as_ref().and_then(|v| v.suggested_write_offset) {
        if w != write_offset {
            println!("To burn exactly with {name}, add --write-offset {w} (it's then saved for next time).");
        }
    }
    Ok(report.ok)
}

/// A `--titles` file, as `render`, `split` and `tags` all read it: one
/// name per line, in track order. Blank lines are skipped (setlists pasted
/// from a page or an info file often have one between sets), so a lone
/// `-` stands for a track with no title. A byte-order mark is dropped.
fn read_titles(path: &Path) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(titles_from(&text))
}

fn titles_from(text: &str) -> Vec<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| if l == "-" { String::new() } else { l.to_string() })
        .collect()
}

/// The warning for a `--titles` file with more names than tracks.
fn extra_titles_warning(path: &Path, names: usize, tracks: usize) -> String {
    format!(
        "warning: {} has {names} names for {tracks} track{}; the last {} not used",
        path.display(),
        if tracks == 1 { "" } else { "s" },
        if names - tracks == 1 { "one is".to_string() } else { format!("{} are", names - tracks) }
    )
}

fn audio_inputs(files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let v = expand_inputs(files, AUDIO_EXTENSIONS, false)?;
    if v.is_empty() {
        bail!("no audio files found");
    }
    Ok(v)
}

/// Run `f` over `items` on `jobs` threads, printing each result line in order of completion.
/// Returns true when every item succeeded.
fn parallel<T: Sync>(
    items: &[T],
    jobs: usize,
    f: impl Fn(&T) -> Result<String> + Sync,
    label: impl Fn(&T) -> String + Sync,
) -> bool {
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let out = Mutex::new(());
    std::thread::scope(|s| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(item) = items.get(i) else { break };
                let res = f(item);
                let _g = out.lock().unwrap_or_else(|e| e.into_inner());
                match res {
                    Ok(msg) => println!("{msg}"),
                    Err(e) => {
                        failed.fetch_add(1, Ordering::SeqCst);
                        println!("FAILED  {}: {e:#}", label(item));
                    }
                }
            });
        }
    });
    failed.load(Ordering::SeqCst) == 0
}

fn run(cmd: Cmd) -> Result<bool> {
    match cmd {
        Cmd::Licenses => {
            print!("{}", include_str!("../../../THIRD_PARTY_NOTICES.md"));
            println!(
                "\nThe full license texts are in LICENSE, THIRD_PARTY_LICENSES.html and the licenses folder\n\
                 of the source code and of each release: https://github.com/mblindsey/taperbench"
            );
            Ok(true)
        }
        Cmd::Len { files, totals, by_disc } => {
            let files = audio_inputs(&files)?;
            let rows = ops::len_rows(&files);
            let report = if totals {
                ops::LenReport::Totals
            } else if by_disc {
                ops::LenReport::ByDisc
            } else {
                ops::LenReport::Files
            };
            print!("{}", ops::format_len_report(&rows, report));
            Ok(rows.iter().all(|(_, r)| r.is_ok()))
        }
        Cmd::Info { files } => {
            let mut ok = true;
            for f in audio_inputs(&files)? {
                match audio::info(&f) {
                    Ok(i) => print!("{}", ops::format_info(&f, &i)),
                    Err(e) => {
                        ok = false;
                        eprintln!("taper: {e}");
                    }
                }
            }
            Ok(ok)
        }
        Cmd::Convert(a) => convert(a, None),
        Cmd::Encode(a) => convert(a, Some(OutputFormat::Flac)),
        Cmd::Decode(a) => convert(a, Some(OutputFormat::Wav)),
        Cmd::Test { files, jobs } => {
            let files = audio_inputs(&files)?;
            use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
            let (unchecked, lossy) = (AtomicBool::new(false), AtomicBool::new(false));
            let ok = parallel(
                &files,
                jobs,
                |f| {
                    test_one(f).map(|m| {
                        unchecked.fetch_or(m == "OK*", Relaxed);
                        lossy.fetch_or(m.starts_with("LOSSY"), Relaxed);
                        format!("{m:<8}{}", f.display())
                    })
                },
                |f| f.display().to_string(),
            );
            println!("{}", if ok { "All files passed." } else { "Some files FAILED." });
            // The legend only for marks that were printed.
            if unchecked.into_inner() {
                println!("(OK* = decoded without errors; the file stores no checksum to compare against.)");
            }
            if lossy.into_inner() {
                println!("(LOSSY = a hybrid WavPack without its .wvc correction file: only the lossy part is there.)");
            }
            Ok(ok)
        }
        Cmd::Checksum(c) => checksum_cmd(c),
        Cmd::Join { files, output, pad_begin, no_pad, out } => {
            let files = audio_inputs(&files)?;
            let spec = out.spec(OutputFormat::Wav);
            let dest = match output {
                Some(o) => o,
                None => {
                    let dir = spec
                        .dir
                        .clone()
                        .unwrap_or_else(|| files[0].parent().map(Path::to_path_buf).unwrap_or_default());
                    dir.join(format!("joined.{}", spec.format.extension()))
                }
            };
            let pad = if no_pad {
                ops::JoinPad::None
            } else if pad_begin {
                ops::JoinPad::Beginning
            } else {
                ops::JoinPad::End
            };
            ops::join(&files, &dest, pad, &spec)?;
            println!("Joined {} files into {}", files.len(), dest.display());
            Ok(true)
        }
        Cmd::Split(a) => split_cmd(a),
        Cmd::Gaps(a) => gaps_cmd(a),
        Cmd::Cmp { a, b } => {
            let r = ops::cmp(&a, &b)?;
            match r {
                CmpResult::Identical => {
                    println!("The audio in these files is identical.");
                    Ok(true)
                }
                CmpResult::FormatsDiffer(x, y) => {
                    println!("The files have different formats: {x} vs {y}.");
                    Ok(false)
                }
                CmpResult::Differ { offset, len_a, len_b } => {
                    println!("The audio differs starting at byte {offset} of the PCM data.");
                    if len_a != len_b {
                        println!("Lengths also differ: {len_a} vs {len_b} bytes.");
                    }
                    Ok(false)
                }
                CmpResult::LengthDiffers { len_a, len_b } => {
                    println!(
                        "The shorter file matches the start of the longer one; lengths are {len_a} and {len_b} bytes."
                    );
                    Ok(false)
                }
            }
        }
        Cmd::Markers { project, format, output } => {
            let p = taper_core::project::Project::open(&project)?;
            let m = taper_core::markers::Markers::from_project(&p)?;
            let bytes = m.write(format);
            match output {
                Some(o) => {
                    taper_core::util::write_file_replacing(&o, &bytes)?;
                    eprintln!("wrote {} markers to {}", m.tracks.len(), o.display());
                }
                None if format == taper_core::markers::MarkerFormat::Midi => {
                    bail!("a MIDI file isn't text: give -o FILE.mid")
                }
                None => print!("{}", String::from_utf8_lossy(&bytes)),
            }
            Ok(true)
        }
        Cmd::Cue { files, per_file, name, output } => {
            let files = audio_inputs(&files)?;
            let text = if per_file {
                let names: Vec<String> =
                    files.iter().map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
                cue::generate_per_file(&names, &[])
            } else {
                let mut lens = Vec::new();
                for f in &files {
                    let i = audio::info(f)?;
                    if !i.format.is_cd_quality() {
                        bail!("{}: cue sheets need CD-quality audio", f.display());
                    }
                    if i.data_len % SECTOR_BYTES != 0 {
                        eprintln!("warning: {} is not on a sector boundary (run `taper fix` first)", f.display());
                    }
                    lens.push(i.data_len);
                }
                cue::generate_joined(&name, &lens, &[])
            };
            match output {
                Some(o) => taper_core::util::write_file_replacing(&o, text.as_bytes())?,
                None => print!("{text}"),
            }
            Ok(true)
        }
        Cmd::Trim { files, begin_only, end_only, sector_aligned, suffix, out } => {
            let spec = out.spec(OutputFormat::Wav);
            each_file_to(
                &files,
                |f| Ok(Some(spec.path_for(f, &suffix))),
                |f| {
                    let dest = spec.path_for(f, &suffix);
                    let (s, e) = ops::trim(f, &dest, !end_only, !begin_only, sector_aligned, &spec)?;
                    let fmt = audio::info(&dest)?.format;
                    Ok(format!(
                        "trimmed {} from start, kept {}  -> {}",
                        format_length(s, fmt),
                        format_length(e - s, fmt),
                        dest.display()
                    ))
                },
            )
        }
        Cmd::Pad { files, begin, suffix, out } => {
            let spec = out.spec(OutputFormat::Wav);
            each_file_to(
                &files,
                |f| Ok(Some(spec.path_for(f, &suffix))),
                |f| {
                    let dest = spec.path_for(f, &suffix);
                    let n = ops::pad(f, &dest, begin, &spec)?;
                    Ok(format!("added {n} bytes of silence  -> {}", dest.display()))
                },
            )
        }
        Cmd::Strip { files, suffix, out } => {
            // Stripping is the point: no recorder metadata either.
            let spec = OutputSpec { keep_meta: taper_core::bwf::KeepMeta::Drop, ..out.spec(OutputFormat::Wav) };
            each_file_to(
                &files,
                |f| Ok(Some(spec.path_for(f, &suffix))),
                |f| {
                    let dest = spec.path_for(f, &suffix);
                    ops::convert(f, &dest, &spec)?;
                    Ok(format!("-> {}", dest.display()))
                },
            )
        }
        Cmd::Resample { files, rate, bits, dither, suffix, out } => {
            if rate.is_none() && bits.is_none() {
                bail!("give --rate and/or --bits");
            }
            each_file_to(
                &files,
                |f| Ok(Some(spec_like_input(&out, f)?.path_for(f, &suffix))),
                |f| {
                    let spec = spec_like_input(&out, f)?;
                    let dest = spec.path_for(f, &suffix);
                    ops::resample_dithered(f, &dest, rate, bits, dither, &spec)?;
                    Ok(format!("-> {}", dest.display()))
                },
            )
        }
        Cmd::Deemph { files, suffix, out } => each_file_to(
            &files,
            |f| Ok(Some(spec_like_input(&out, f)?.path_for(f, &suffix))),
            |f| {
                let spec = spec_like_input(&out, f)?;
                let dest = spec.path_for(f, &suffix);
                ops::deemphasize(f, &dest, &spec)?;
                Ok(format!("-> {}", dest.display()))
            },
        ),
        Cmd::Process(a) => process_cmd(*a),
        Cmd::Render(a) => render_cmd(*a),
        Cmd::Dc { files, measure: true, .. } => each_file_to(
            &files,
            |_| Ok(None),
            |f| {
                let dc = taper_core::repair::measure_dc(f)?;
                Ok(dc.iter().map(|&d| taper_core::repair::dc_percent(d)).collect::<Vec<_>>().join("  "))
            },
        ),
        Cmd::Dc { files, suffix, out, .. } => each_file_to(
            &files,
            |f| Ok(Some(spec_like_input(&out, f)?.path_for(f, &suffix))),
            |f| {
                let spec = spec_like_input(&out, f)?;
                let dest = spec.path_for(f, &suffix);
                let dc = taper_core::repair::remove_dc(f, &dest, &spec)?;
                let dc: Vec<String> = dc.iter().map(|&d| taper_core::repair::dc_percent(d)).collect();
                Ok(format!("removed {} -> {}", dc.join("  "), dest.display()))
            },
        ),
        Cmd::Repair { log: Some(log), .. } => repair_log_cmd(&log),
        Cmd::Repair { files, at, suffix, out, .. } => each_file_to(
            &files,
            |f| Ok(Some(spec_like_input(&out, f)?.path_for(f, &suffix))),
            |f| {
                use taper_core::repair::{self, Spot, SpotResult};
                let rate = taper_core::audio::open(f)?.format().sample_rate;
                let spots = at
                    .iter()
                    .map(|a| {
                        let (t, ms) = a.split_once('+').unwrap_or((a, "2"));
                        let start = repair::parse_time(t, rate).ok_or_else(|| anyhow!("bad time {t:?} in --at"))?;
                        let ms: f64 =
                            ms.trim().trim_end_matches("ms").parse().map_err(|_| anyhow!("bad length {ms:?}"))?;
                        let frames = ((ms / 1000.0 * rate as f64).round() as u64).max(1);
                        Ok(Spot { start, frames })
                    })
                    .collect::<Result<Vec<_>>>()?;
                let spec = spec_like_input(&out, f)?;
                let dest = spec.path_for(f, &suffix);
                let done = repair::repair_file(f, &dest, &spec, &spots)?;
                let lines: Vec<String> = done
                    .iter()
                    .map(|r| match r {
                        SpotResult::Repaired(s) => format!("repaired {}", repair::describe_spot(s, rate)),
                        SpotResult::TooLong(s) => format!("NOT repaired {}: too long", repair::describe_spot(s, rate)),
                    })
                    .collect();
                Ok(format!("{} -> {}", lines.join(", "), dest.display()))
            },
        ),
        Cmd::Levels { files, channels } => levels_cmd(&files, channels.as_ref().map(|c| c.0.as_slice())),
        Cmd::Clips { files, list } => clips_cmd(&files, list),
        Cmd::Polywav(c) => polywav_cmd(c),
        Cmd::Plugins(c) => plugins_cmd(c),
        Cmd::Replaygain { files, dry_run, no_album } => replaygain_cmd(&files, dry_run, no_album),
        Cmd::Rename { files, pattern, dry_run } => {
            let mut exts = tags::TAG_EXTENSIONS.to_vec();
            exts.extend(AUDIO_EXTENSIONS.iter().filter(|e| !exts.contains(e)).collect::<Vec<_>>());
            let files = expand_inputs(&files, &exts, false)?;
            if files.is_empty() {
                bail!("no audio files found");
            }
            let plan = ops::rename_plan(&files, &pattern)?;
            for (s, d) in &plan {
                println!("{} -> {}", s.display(), d.file_name().unwrap_or_default().to_string_lossy());
            }
            if !dry_run {
                ops::rename_apply(&plan)?;
            }
            Ok(true)
        }
        Cmd::LossyCheck { files, jobs } => {
            use taper_core::spectrum::{analyze, Verdict};
            let files = audio_inputs(&files)?;
            let suspicious = AtomicUsize::new(0);
            let ok = parallel(
                &files,
                jobs,
                |f| {
                    let r = analyze(f)?;
                    let k = r.cutoff_hz / 1000.0;
                    Ok(match r.verdict {
                        Verdict::FullBandwidth => format!("OK      {}: full bandwidth (to {k:.1} kHz)", f.display()),
                        Verdict::GradualRolloff => format!(
                            "OK      {}: highs roll off gradually to {k:.1} kHz (analog lineage or source, not a lossy shelf)",
                            f.display()
                        ),
                        Verdict::BrickWall => {
                            suspicious.fetch_add(1, Ordering::Relaxed);
                            format!(
                                "LOSSY?  {}: brick-wall cutoff at {k:.1} kHz ({:.0} dB drop), typical of {}",
                                f.display(),
                                r.drop_db,
                                r.likely_source().unwrap_or("lossy encoding")
                            )
                        }
                        Verdict::Inconclusive => format!("?       {}: too short or quiet to judge", f.display()),
                    })
                },
                |f| f.display().to_string(),
            );
            let n = suspicious.into_inner();
            if n > 0 {
                println!("\n{n} file(s) look like they were decoded from lossy audio.");
            }
            Ok(ok && n == 0)
        }
        Cmd::Profile(c) => profile_cmd(c),
        Cmd::Abbr { band, online, set } => abbr_cmd(&band, online, set),
        Cmd::Setlist { artist, date, url, source, refresh, sources, nearby, profile } => {
            setlist_cmd(artist, date, url, source, refresh, sources, nearby, profile.as_deref())
        }
        Cmd::Infofile(a) => infofile_cmd(a),
        Cmd::Name(a) => name_cmd(a),
        Cmd::Fix(a) => fix_cmd(a),
        Cmd::Torrent(t) => torrent_cmd(t),
        Cmd::Tags(t) => tags_cmd(t),
        Cmd::Skt(c) => skt_cmd(c),
        Cmd::Integrate(c) => integrate_cmd(c),
        Cmd::Rip(a) => rip_cmd(a),
        Cmd::Burn(a) => burn_cmd(a),
        Cmd::Import(a) => import_cmd(a),
        Cmd::Download(a) => download_cmd(a),
        Cmd::Insert(a) => insert_cmd(a),
    }
}

fn import_cmd(a: ImportArgs) -> Result<bool> {
    use taper_core::discimport::{self, ImportOptions, Progress, RealDisc};
    let source = match a.source {
        Some(s) => s,
        None => {
            let discs = discimport::data_discs();
            match discs.as_slice() {
                [one] => one.clone(),
                [] if a.list => {
                    println!("No data discs mounted.");
                    return Ok(true);
                }
                [] => bail!("no data disc found: insert one, or name its folder"),
                _ => bail!(
                    "several data discs are mounted; name one: {}",
                    discs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")
                ),
            }
        }
    };
    if taper_core::util::has_ext(&source, &["iso", "nrg", "ccd", "img", "bin", "mdf"]) {
        bail!(
            "{}: open disc images with your system first (double-click an .iso on macOS or Windows; on Linux \
             open it with Disk Image Mounter), then import the disc that appears. For an audio CD image, give its \
             .cue sheet",
            source.display()
        );
    }
    if taper_core::util::has_ext(&source, &["cue"]) {
        let to = a.to.context("--to is needed")?;
        let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "CD".into());
        let spec = OutputSpec { format: a.format, dir: Some(to.join(stem)), ..Default::default() };
        let (files, notes) = taper_core::cdimage::extract(&source, &spec, &mut |d, t| eprintln!("  track {d} of {t}"))?;
        for n in notes {
            println!("{n}");
        }
        for f in &files {
            println!("Wrote {}", f.display());
        }
        return Ok(true);
    }
    if a.list {
        for d in discimport::data_discs() {
            println!("Disc: {}", d.display());
        }
        let scan = discimport::scan(&source)?;
        println!("{}:", source.display());
        for s in &scan.shows {
            println!(
                "  {}  ({} files, {} audio, {} checksum files, {} MB)",
                s.name,
                s.files.len(),
                s.audio,
                s.checksums,
                s.bytes.div_ceil(1 << 20)
            );
        }
        for (p, why) in &scan.unreadable {
            println!("  can't read {}: {why}", p.display());
        }
        return Ok(scan.unreadable.is_empty());
    }
    let opts = ImportOptions {
        dest: a.to.context("--to is needed")?,
        retries: a.retries,
        max_bad_sectors: a.max_bad_sectors,
        verify: !a.no_verify,
        restore_names: !a.keep_names,
        only: a.shows,
    };
    let mut line = ProgressLine::new();
    let mut progress = |p: Progress| match p {
        Progress::Show(s) => line.stage(&format!("Copying {s}")),
        Progress::Note(n) => line.note(&format!("  {n}")),
        Progress::Bytes(d, t) => line.update(Unit::Bytes, d, t),
    };
    let report = discimport::import(&RealDisc, &source, &opts, &mut progress, &|| false);
    line.finish();
    let report = report?;
    print!("{}", report.text());
    Ok(report.ok())
}

fn download_cmd(a: DownloadArgs) -> Result<bool> {
    use taper_core::iadownload::{self, Outcome};
    let Some(id) = iadownload::identifier_of(&a.item) else {
        bail!("{:?} isn't an archive.org identifier or link", a.item)
    };
    let Some(all) = iadownload::item_contents(&id)? else { bail!("archive.org has no item {id}") };
    let files = iadownload::wanted(&all, a.all);
    if a.list {
        for f in &files {
            println!("{:>12}  {:<16} {}", f.size, f.format, f.name);
        }
        return Ok(true);
    }
    if files.is_empty() {
        bail!("{id} has no files to download");
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    eprintln!("{id}: {} files, {} MB", files.len(), total / 1_000_000);
    let line = std::cell::RefCell::new(ProgressLine::new());
    let res = iadownload::download(
        &id,
        &files,
        &a.to,
        |f, o| {
            line.borrow_mut().end_line();
            match o {
                Outcome::Downloaded => println!("ok      {}", f.name),
                Outcome::AlreadyHere => println!("kept    {} (already here, {})", f.name, iadownload::kept_by(f)),
                Outcome::Failed(why) => println!("FAILED  {}: {why}", f.name),
            }
        },
        |d, t| line.borrow_mut().update(Unit::Bytes, d, t),
        || false,
    );
    line.borrow_mut().finish();
    let (folder, outcomes) = res?;
    let failed = outcomes.iter().filter(|(_, o)| matches!(o, Outcome::Failed(_))).count();
    println!(
        "{}: {} in {}",
        if failed == 0 { "OK" } else { "FAILED" },
        iadownload::checked_by(&files, &outcomes),
        folder.display()
    );
    Ok(failed == 0)
}

fn insert_cmd(a: InsertArgs) -> Result<bool> {
    use taper_core::inserts::{self, Content, Kind, Paper};
    let mut kinds = Vec::new();
    for k in &a.kind {
        let Some(ks) = Kind::parse(k) else {
            bail!("unknown insert {k:?}: use cd, cd-front, cd-tray, dvd, cassette or dat")
        };
        kinds.extend(ks);
    }
    let paper = match a.paper.trim().to_ascii_lowercase().as_str() {
        "letter" | "us" => Paper::Letter,
        "a4" => Paper::A4,
        p => bail!("unknown paper {p:?}: use letter or a4"),
    };
    let text = std::fs::read(&a.info).map_err(|e| anyhow!("{}: {e}", a.info.display()))?;
    let mut c = Content::from_info_file(&String::from_utf8_lossy(&text));
    for (field, v) in [(&mut c.artist, a.artist), (&mut c.date, a.date), (&mut c.venue, a.venue), (&mut c.city, a.city)]
    {
        if let Some(v) = v {
            *field = v;
        }
    }
    if c.is_empty() {
        bail!("{}: no band, date, venue or tracks found", a.info.display());
    }
    let load = |p: &Option<PathBuf>| p.as_deref().map(inserts::load_picture).transpose();
    let (p1, p2) = (load(&a.picture)?, load(&a.picture2)?);
    let pdf = inserts::make_pdf(&kinds, &c, [p1.as_ref(), p2.as_ref()], paper);
    let out = a.output.unwrap_or_else(|| {
        let stem = a.info.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "show".into());
        a.info.with_file_name(format!("{stem}-inserts.pdf"))
    });
    std::fs::write(&out, pdf).map_err(|e| anyhow!("{}: {e}", out.display()))?;
    let names: Vec<&str> = Kind::ALL.iter().filter(|k| kinds.contains(k)).map(|k| k.label()).collect();
    println!("{}: {} ({} tracks)", out.display(), names.join(", "), c.tracks());
    println!("Print at 100 % (actual size, not \"fit to page\"), cut on the solid lines, fold on the dashed ones.");
    Ok(true)
}

fn integrate_cmd(c: IntegrateCmd) -> Result<bool> {
    use taper_core::integrate;
    match c {
        IntegrateCmd::Install { app } => {
            let app = match app.or_else(integrate::find_app) {
                Some(a) => a,
                None => bail!(
                    "couldn't find the TaperBench desktop app (taperbench); name it with --app, \
                     or use Tools > Right-click menus in the app"
                ),
            };
            let app = app.canonicalize().with_context(|| app.display().to_string())?;
            for line in integrate::install(&app)? {
                println!("wrote {line}");
            }
            println!("Right-click menus added; they start {}.", app.display());
            Ok(true)
        }
        IntegrateCmd::Uninstall => {
            integrate::uninstall()?;
            println!("Right-click menus removed.");
            Ok(true)
        }
        IntegrateCmd::Status => {
            match integrate::status() {
                integrate::Status::NotInstalled => println!("Right-click menus: not installed"),
                integrate::Status::Installed(Some(app)) => {
                    println!("Right-click menus: installed, starting {}", app.display())
                }
                integrate::Status::Installed(None) => println!("Right-click menus: installed"),
            }
            for a in integrate::ACTIONS {
                println!("  {:<28} {}", a.label, a.help);
            }
            Ok(true)
        }
    }
}

fn skt_cmd(c: SktCmd) -> Result<bool> {
    use taper_core::shorten::{self, Check, Placement, TableLocation};
    let shn_inputs = |files: &[PathBuf]| -> Result<Vec<PathBuf>> {
        let v = expand_inputs(files, &["shn"], false)?;
        if v.is_empty() {
            bail!("no .shn files found");
        }
        Ok(v)
    };
    let place = |l: &TableLocation| match l {
        TableLocation::Appended { .. } => "appended table".to_string(),
        TableLocation::File(p) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    };
    let mut ok = true;
    let mut report = |f: &Path, r: Result<String>| match r {
        Ok(m) => println!("{}: {m}", f.display()),
        Err(e) => {
            ok = false;
            println!("FAILED  {}: {e:#}", f.display());
        }
    };
    match c {
        SktCmd::Add { files, skt } => {
            let where_ = if skt { Placement::File } else { Placement::Append };
            for f in shn_inputs(&files)? {
                let r = shorten::write_table(&f, where_).map_err(Into::into).map(|t| {
                    let at = if skt { "wrote .skt" } else { "appended" };
                    format!("{at} ({} entries)", t.entries.len())
                });
                report(&f, r);
            }
        }
        SktCmd::Check { files } => {
            for f in shn_inputs(&files)? {
                let r = shorten::check(&f).map_err(Into::into).and_then(|c| match c {
                    Check::Missing => Ok("no seek table".to_string()),
                    Check::Ok(l) => Ok(format!("OK ({})", place(&l))),
                    Check::Mismatch(l, why) => Err(anyhow!("{} does not match the audio: {why}", place(&l))),
                });
                report(&f, r);
            }
        }
        SktCmd::Remove { files } => {
            for f in shn_inputs(&files)? {
                let r = shorten::remove_table(&f)
                    .map_err(Into::into)
                    .map(|had| if had { "removed" } else { "had no seek table" }.to_string());
                report(&f, r);
            }
        }
    }
    Ok(ok)
}

fn each_file(files: &[PathBuf], f: impl Fn(&Path) -> Result<String>) -> Result<bool> {
    each_file_to(files, |_| Ok(None), f)
}

/// [`each_file`] for jobs that write one output per file: `dest` names it,
/// and the whole batch's outputs are checked first (see
/// `util::check_batch_outputs`), before anything is written.
fn each_file_to(
    files: &[PathBuf],
    dest: impl Fn(&Path) -> Result<Option<PathBuf>>,
    f: impl Fn(&Path) -> Result<String>,
) -> Result<bool> {
    let inputs = audio_inputs(files)?;
    let mut pairs = Vec::new();
    for p in &inputs {
        if let Some(d) = dest(p)? {
            pairs.push((std::slice::from_ref(p), d));
        }
    }
    taper_core::util::check_batch_outputs(&pairs)?;
    let mut ok = true;
    for p in inputs {
        match f(&p) {
            Ok(m) => println!("{}: {m}", p.display()),
            Err(e) => {
                ok = false;
                println!("FAILED  {}: {e:#}", p.display());
            }
        }
    }
    Ok(ok)
}

fn test_one(f: &Path) -> Result<&'static str> {
    let kind = audio::detect(f)?;
    Ok(match audio::test_file(f)? {
        VerifyOutcome::Ok => "OK",
        // Decoded cleanly, but there was no stored MD5 to compare against.
        VerifyOutcome::NoMd5 => match kind {
            audio::AudioKind::Wav | audio::AudioKind::Aiff => "OK",
            _ => "OK*",
        },
        VerifyOutcome::Md5Mismatch => bail!("the audio does not match the MD5 stored in the file"),
        // A hybrid WavPack without its .wvc: fine, but not lossless.
        VerifyOutcome::Lossy => "LOSSY",
    })
}

fn convert(a: ConvertArgs, forced: Option<OutputFormat>) -> Result<bool> {
    let files = audio_inputs(&a.files)?;
    let mut spec = a.out.spec(forced.unwrap_or(OutputFormat::Flac));
    if let Some(f) = forced {
        if a.out.format.is_some_and(|x| x != f) {
            bail!("this command always writes {f}; use `taper convert` for other formats");
        }
        spec.format = f;
    }
    let pairs: Vec<(&[PathBuf], PathBuf)> =
        files.iter().map(|f| (std::slice::from_ref(f), spec.convert_path(f))).collect();
    taper_core::util::check_batch_outputs(&pairs)?;
    let written: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    // Sources to delete (--delete-source), once everything asked for is
    // written: never before the checksum files, so a failed one leaves
    // the originals.
    let deletable: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let ok = parallel(
        &files,
        a.jobs,
        |f| {
            let dest = spec.convert_path(f);
            ops::convert(f, &dest, &spec)?;
            let mut keep = None;
            // WAV and AIFF stay canonical (no tag chunks) for trading;
            // Wave64, AU and CAF have no tags TaperBench writes.
            if !a.no_tags && spec.format.holds_tags() && !matches!(spec.format, OutputFormat::Wav | OutputFormat::Aiff)
            {
                // The audio is fine either way; a tag problem is only a
                // warning, but the source keeps the tags, so it stays.
                if let Err(e) = tags::copy(f, &dest) {
                    eprintln!("warning: tags not copied to {}: {e}", dest.display());
                    keep = Some("its tags weren't copied".to_string());
                }
            }
            if a.delete_source {
                match keep.map_or_else(|| safe_to_delete(f, &dest, spec.format), Err) {
                    Ok(()) => deletable.lock().unwrap_or_else(|e| e.into_inner()).push(f.clone()),
                    Err(why) => eprintln!("warning: kept {}: {why}", f.display()),
                }
            }
            written.lock().unwrap_or_else(|e| e.into_inner()).push(dest.clone());
            Ok(format!("OK      {} -> {}", f.display(), dest.display()))
        },
        |f| f.display().to_string(),
    );
    let mut written = written.into_inner().unwrap();
    natural_sort_paths(&mut written);
    if a.ffp && spec.format == OutputFormat::Flac {
        write_checksums_per_folder(ChecksumKind::Ffp, &written)?;
    }
    if a.md5 {
        write_checksums_per_folder(ChecksumKind::Md5, &written)?;
    }
    let mut ok = ok;
    for f in deletable.into_inner().unwrap() {
        match std::fs::remove_file(&f) {
            Ok(()) => println!("Deleted {}", f.display()),
            Err(e) => {
                ok = false;
                println!("FAILED  could not delete {}: {e}", f.display());
            }
        }
    }
    Ok(ok)
}

/// Whether `--delete-source` may delete `src` now that `dest` is written
/// from it: `src` must be complete (`taper test` passes: a truncated WAV
/// converts, as much of it as there is, but the original is kept as the
/// evidence), and a lossless copy must hold exactly the same audio.
fn safe_to_delete(src: &Path, dest: &Path, out: OutputFormat) -> std::result::Result<(), String> {
    match audio::test_file(src) {
        Ok(VerifyOutcome::Ok | VerifyOutcome::NoMd5) => {}
        Ok(VerifyOutcome::Lossy) => return Err("it is a hybrid WavPack without its .wvc".into()),
        Ok(VerifyOutcome::Md5Mismatch) => return Err("its audio doesn't match the MD5 stored in it".into()),
        Err(e) => return Err(format!("it didn't pass `taper test` ({e})")),
    }
    // DSD and lossy sources become other audio, so only their decode is checked.
    if !out.is_lossy() && matches!(audio::source(src), Ok(audio::Source::Pcm(_))) {
        match ops::cmp(src, dest) {
            Ok(ops::CmpResult::Identical) => {}
            Ok(_) => return Err(format!("{} doesn't hold exactly the same audio", dest.display())),
            Err(e) => return Err(format!("couldn't compare it with {} ({e})", dest.display())),
        }
    }
    Ok(())
}

/// One checksum file per folder, named after the folder (etree convention).
/// A list already there keeps its entries for the folder's other files
/// (see `checksum::merge_existing`).
fn write_checksums_per_folder(kind: ChecksumKind, files: &[PathBuf]) -> Result<()> {
    let mut by_dir: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for f in files {
        let d = f.parent().map(Path::to_path_buf).unwrap_or_default();
        match by_dir.iter_mut().find(|(x, _)| *x == d) {
            Some((_, v)) => v.push(f.clone()),
            None => by_dir.push((d, vec![f.clone()])),
        }
    }
    for (dir, list) in by_dir {
        let out = default_checksum_path(&dir, kind);
        let text = checksum::create(kind, &list, &out, |_| {})?;
        let text = checksum::merge_existing(kind, &out, &text);
        taper_core::util::write_file_replacing(&out, text.as_bytes())?;
        println!("Wrote {}", out.display());
    }
    Ok(())
}

fn default_checksum_path(dir: &Path, kind: ChecksumKind) -> PathBuf {
    let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let name = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "checksums".into());
    dir.join(format!("{name}.{}", kind.extension()))
}

fn checksum_cmd(c: ChecksumCmd) -> Result<bool> {
    match c {
        ChecksumCmd::Create { kind, files, output, recursive, force } => {
            let all = expand_inputs(&files, &[], false)?;
            let mut list: Vec<PathBuf> = if files.iter().any(|f| f.is_dir()) {
                let mut v = Vec::new();
                for f in &files {
                    if f.is_dir() {
                        let mut found = expand_all(f, recursive)?;
                        found.retain(|p| checksum::applies_to(kind, p));
                        v.extend(found);
                    } else {
                        v.push(f.clone());
                    }
                }
                v
            } else {
                all
            };
            if list.is_empty() {
                bail!("no files for a .{} checksum file", kind.extension());
            }
            natural_sort_paths(&mut list);
            let out = match output {
                Some(o) => o,
                None => {
                    let base = if files.len() == 1 && files[0].is_dir() {
                        files[0].clone()
                    } else {
                        list[0].parent().map(Path::to_path_buf).unwrap_or_default()
                    };
                    default_checksum_path(&base, kind)
                }
            };
            if out.exists() && !force {
                bail!("{} already exists (use --force to replace it)", out.display());
            }
            let text = checksum::create(kind, &list, &out, |p| eprintln!("  {}", p.display()))?;
            taper_core::util::write_file_new_or_replacing(&out, force, text.as_bytes())?;
            println!("Wrote {} ({} files)", out.display(), list.len());
            Ok(true)
        }
        ChecksumCmd::Verify { files } => {
            let mut all_ok = true;
            let mut list = Vec::new();
            for f in &files {
                if f.is_dir() {
                    list.extend(expand_inputs(std::slice::from_ref(f), &["md5", "ffp", "st5", "sfv"], false)?);
                } else {
                    list.push(f.clone());
                }
            }
            if list.is_empty() {
                bail!("no checksum files found");
            }
            for cf in list {
                println!("{}:", cf.display());
                let (mut ok, mut bad) = (0, 0);
                let res = checksum::verify(&cf, |l| {
                    let tag = match &l.status {
                        Status::Ok => "OK".to_string(),
                        Status::Mismatch { actual } => format!("FAILED (got {actual})"),
                        Status::Missing => "MISSING".to_string(),
                        Status::Error(e) => format!("ERROR ({e})"),
                    };
                    println!("  {:<8} {}", tag, l.name);
                    let _ = std::io::stdout().flush();
                });
                match res {
                    Ok(lines) => {
                        for l in &lines {
                            if l.status == Status::Ok {
                                ok += 1
                            } else {
                                bad += 1
                            }
                        }
                        println!("  {ok} OK, {bad} problem(s)");
                        if bad > 0 {
                            all_ok = false;
                        }
                    }
                    Err(e) => {
                        all_ok = false;
                        println!("  ERROR: {e}");
                    }
                }
            }
            Ok(all_ok)
        }
    }
}

fn expand_all(dir: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).with_context(|| dir.display().to_string())? {
        let p = e?.path();
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if name.starts_with('.') || name == "Thumbs.db" || name == "desktop.ini" {
            continue;
        }
        if p.is_dir() {
            if recursive {
                out.extend(expand_all(&p, true)?);
            }
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

fn split_cmd(a: SplitArgs) -> Result<bool> {
    let info = audio::info(&a.file)?;
    let fmt = info.format;
    let mut names = SplitNames::default();
    // A point past the end is reported as it was typed, not as the byte
    // offset it was rounded to.
    let typed = |l: &str| -> Result<u64> {
        let b = parse_split_point(l, fmt).map_err(|e| anyhow!(e))?;
        if b > info.data_len {
            bail!(
                "split point {l} is beyond the end of the audio ({})",
                taper_core::timefmt::format_length(info.data_len, fmt)
            );
        }
        Ok(b)
    };
    let points: Vec<u64> = if let Some(p) = &a.points {
        let text = std::fs::read_to_string(p).with_context(|| p.display().to_string())?;
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(typed)
            .collect::<Result<_>>()?
    } else if !a.at.is_empty() {
        a.at.iter().map(|l| typed(l)).collect::<Result<_>>()?
    } else if let Some(c) = &a.cue {
        let sheet = cue::read(c)?;
        sheet.one_file().map_err(|e| anyhow!(e))?;
        names.titles = sheet.tracks.iter().map(|t| t.title.clone()).collect();
        names.performers =
            sheet.tracks.iter().map(|t| t.performer.clone().or_else(|| sheet.performer.clone())).collect();
        names.first = sheet.tracks.first().map(|t| t.number).unwrap_or(1);
        if a.names.is_none() && names.titles.iter().any(Option::is_some) {
            names.pattern = "%n %t".into();
        }
        // Cue times are CD frames (1/75 s); converted exactly for hi-res audio too.
        sheet.split_points_for(&fmt)
    } else if let Some(m) = a.every {
        // NaN fails this test too.
        if !(m > 0.0 && m.is_finite()) {
            bail!("--every must be a positive number of minutes");
        }
        let step = (m * 60.0 * fmt.bytes_per_sec() as f64) as u64;
        let step =
            if fmt.is_cd_quality() { step - step % SECTOR_BYTES } else { step - step % fmt.block_align() as u64 };
        // A step that rounds to nothing would never reach the end.
        if step == 0 {
            bail!("--every {m} is shorter than one {}", if fmt.is_cd_quality() { "CD sector" } else { "sample" });
        }
        (1..).map(|k| k * step).take_while(|&p| p < info.data_len).collect()
    } else {
        bail!("give split points with --points, --at, --cue or --every");
    };
    if let Some(t) = &a.titles {
        let titles = read_titles(t)?;
        if titles.len() > points.len() + 1 {
            eprintln!("{}", extra_titles_warning(t, titles.len(), points.len() + 1));
        }
        names.titles = titles.into_iter().map(|n| Some(n).filter(|s| !s.is_empty())).collect();
        if a.names.is_none() {
            names.pattern = "%n %t".into();
        }
    }
    if let Some(n) = a.names {
        names.pattern = n;
    }
    let spec = a.out.spec(OutputFormat::Wav);
    let done = ops::split_checked(&a.file, &points, &names, &spec)?;
    for w in &done.warnings {
        eprintln!("{w}");
    }
    for w in &done.written {
        println!("{}", w.display());
    }
    Ok(true)
}

fn gaps_cmd(a: GapsArgs) -> Result<bool> {
    use taper_core::silence::{self, GapSettings};
    if !(1.0..=10.0).contains(&a.sensitivity) {
        bail!("--sensitivity goes from 1 to 10");
    }
    let fmt = audio::info(&a.file)?.format;
    let layout = vec![vec![a.file.clone()]];
    let env = silence::scan_layout(&layout, None, |_| true)?.ok_or_else(|| anyhow!("cancelled"))?;
    let settings = GapSettings {
        below_db: silence::sensitivity_db(a.sensitivity),
        min_gap_secs: a.min_gap,
        min_track_secs: a.min_track,
        snap_cd: !a.no_snap,
        max_splits: a.songs.map(|n| n.saturating_sub(1)),
    };
    let r = silence::find_gaps(&env, &settings, &[]);
    let time = |frame: u64| format_length(frame * fmt.block_align() as u64, fmt);
    let mut text = format!(
        "# Suggested splits for {}: check each one before splitting.\n",
        a.file.file_name().unwrap_or_default().to_string_lossy()
    );
    if let (Some(l), Some(b)) = (r.loudness_db, r.bass_db) {
        text += &format!(
            "# Show level {l:.1} dBFS, bass {b:.1} dBFS; gaps are {:.0} dB under either.\n",
            settings.below_db
        );
    }
    for g in &r.gaps {
        text += &format!(
            "# gap {} to {}, {}\n{}\n",
            time(g.start),
            time(g.end),
            if g.bass_only { "the band stopped (crowd or talk)" } else { "quiet" },
            time(g.split)
        );
    }
    if r.skipped > 0 {
        text += &format!("# {} more gap(s) left out (tracks too short, or more than the setlist)\n", r.skipped);
    }
    match &a.output {
        Some(p) => {
            std::fs::write(p, &text).with_context(|| p.display().to_string())?;
            eprintln!("{} suggested split(s) written to {}", r.gaps.len(), p.display());
        }
        None => print!("{text}"),
    }
    if r.gaps.is_empty() {
        eprintln!("No gaps found: try a higher --sensitivity or a shorter --min-gap");
    }
    Ok(true)
}

fn fix_cmd(a: FixArgs) -> Result<bool> {
    let files = audio_inputs(&a.files)?;
    if a.check {
        let rows = ops::len_rows(&files);
        let mut any = false;
        for (p, r) in &rows {
            let r = r.as_ref().map_err(|e| anyhow!("{e}"))?;
            if !r.info.format.is_cd_quality() {
                println!("not CD quality  {}", p.display());
            } else if r.has_sbe() {
                any = true;
                println!("SBE ({:>4} bytes over)  {}", r.info.data_len % SECTOR_BYTES, p.display());
            } else {
                println!("ok                     {}", p.display());
            }
        }
        println!("{}", if any { "Sector boundary errors found." } else { "No sector boundary errors." });
        return Ok(!any);
    }
    let shift = if a.forward {
        BreakShift::Forward
    } else if a.nearest {
        BreakShift::Nearest
    } else {
        BreakShift::Backward
    };
    let spec = a.out.spec(OutputFormat::Wav);
    // Beside the originals, fixed files get shntool's `-fixed` names; in
    // another folder they keep their own.
    let suffix = a.suffix.unwrap_or_else(|| if spec.dir.is_some() { String::new() } else { "-fixed".into() });
    let opts = FixOptions { shift, no_pad_last: a.no_pad, suffix, write_unchanged: a.all };
    // `ops::fix` refuses any output that is one of the files read, however
    // it is spelled and whatever --force says.
    let res = ops::fix(&files, &opts, &spec).map_err(|e| match e.to_string() {
        m if m.contains("also being read") => anyhow!("{m}, or give the fixed files a --suffix"),
        m => anyhow!(m),
    })?;
    for (plan, out) in res {
        match out {
            Some(o) => println!(
                "fixed      {} -> {}{}",
                plan.input.display(),
                o.display(),
                if plan.padding > 0 { format!(" (+{} bytes silence)", plan.padding) } else { String::new() }
            ),
            None => println!("unchanged  {}", plan.input.display()),
        }
    }
    Ok(true)
}

fn torrent_cmd(t: TorrentCmd) -> Result<bool> {
    match t {
        TorrentCmd::Create { path, trackers, private, comment, source, piece_size, output, force } => {
            let opts = torrent::CreateOptions {
                trackers,
                comment,
                private,
                source,
                piece_length: piece_size.map(|k| k * 1024),
                creation_date: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs() as i64),
            };
            let name = std::fs::canonicalize(&path)
                .ok()
                .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
                .ok_or_else(|| anyhow!("{}: not found", path.display()))?;
            let out = output.unwrap_or_else(|| {
                path.parent().map(Path::to_path_buf).unwrap_or_default().join(format!("{name}.torrent"))
            });
            if out.exists() && !force {
                bail!("{} already exists (use --force to replace it)", out.display());
            }
            let abs = std::fs::canonicalize(&path)?;
            let bytes = torrent::create(&abs, &opts, |_, _| {})?;
            taper_core::util::write_file_new_or_replacing(&out, force, &bytes)?;
            let t = torrent::parse(&bytes).map_err(|e| anyhow!(e))?;
            println!(
                "Wrote {} ({} files, {} pieces of {} KiB, info hash {})",
                out.display(),
                t.files().len(),
                t.pieces.len(),
                t.piece_length / 1024,
                t.info_hash_hex()
            );
            if opts.trackers.is_empty() {
                println!("Note: no tracker URL given (use --tracker).");
            }
            Ok(true)
        }
        TorrentCmd::Info { file } => {
            let t = torrent::read(&file)?;
            println!("Name:         {}", t.name);
            println!("Info hash:    {}", t.info_hash_hex());
            println!("Total size:   {} bytes", t.total_length());
            println!("Pieces:       {} x {} KiB", t.pieces.len(), t.piece_length / 1024);
            println!("Private:      {}", if t.private { "yes" } else { "no" });
            if let Some(a) = &t.announce {
                println!("Tracker:      {a}");
            }
            for tier in t.announce_list.iter().skip(1) {
                println!("              {}", tier.join(", "));
            }
            if let Some(c) = &t.comment {
                println!("Comment:      {c}");
            }
            if let Some(s) = &t.source {
                println!("Source:       {s}");
            }
            if let Some(c) = &t.created_by {
                println!("Created by:   {c}");
            }
            if let Some(d) = t.creation_date {
                println!("Created:      {d} (Unix time)");
            }
            println!("Files:");
            for f in t.files() {
                println!("  {:>14}  {}", f.length, f.path.join("/"));
            }
            Ok(true)
        }
        TorrentCmd::Verify { file, data } => {
            let t = torrent::read(&file)?;
            let dir = data.unwrap_or_else(|| file.parent().map(Path::to_path_buf).unwrap_or_default());
            let r = torrent::verify(&t, &dir, |_, _| {})?;
            for (name, why) in &r.file_problems {
                println!("  {why:<10} {name}");
            }
            for name in &r.damaged_files {
                println!("  damaged    {name}");
            }
            println!("{} of {} pieces OK", r.pieces_ok, r.pieces_total);
            println!(
                "{}",
                if r.complete() { "All files are complete and correct." } else { "Some data is missing or damaged." }
            );
            Ok(r.complete())
        }
    }
}

// ---------------------------------------------------------------- tags

#[derive(Subcommand)]
enum TagsCmd {
    /// Print the tags in each file
    Show {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Write tags (fields you don't give are kept, unless --clear)
    Set(Box<TagSetArgs>),
    /// Copy all tags and album art from one file to another
    Copy { from: PathBuf, to: PathBuf },
    /// Remove all tags and album art
    Remove {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

#[derive(Args)]
struct TagSetArgs {
    /// Files, in track order (folders are expanded and sorted naturally)
    #[arg(required = true)]
    files: Vec<PathBuf>,
    #[arg(long)]
    title: Option<String>,
    #[arg(long)]
    artist: Option<String>,
    #[arg(long)]
    album_artist: Option<String>,
    #[arg(long)]
    album: Option<String>,
    /// Recording date: YYYY, YYYY-MM or YYYY-MM-DD
    #[arg(long)]
    date: Option<String>,
    #[arg(long)]
    track: Option<u32>,
    /// Total number of tracks
    #[arg(long)]
    tracks: Option<u32>,
    #[arg(long)]
    disc: Option<u32>,
    /// Total number of discs
    #[arg(long)]
    discs: Option<u32>,
    #[arg(long)]
    genre: Option<String>,
    #[arg(long)]
    comment: Option<String>,
    #[arg(long)]
    venue: Option<String>,
    #[arg(long)]
    location: Option<String>,
    /// Recording source (e.g. "Schoeps MK4 > Sound Devices MixPre-6")
    #[arg(long)]
    source: Option<String>,
    #[arg(long)]
    lineage: Option<String>,
    #[arg(long)]
    taper: Option<String>,
    /// Any other field, as KEY=VALUE (repeatable)
    #[arg(long = "field", value_name = "KEY=VALUE")]
    fields: Vec<String>,
    /// Front cover image (JPEG, PNG or GIF), embedded in every file
    #[arg(long)]
    cover: Option<PathBuf>,
    /// Remove the album art, keeping the other tags
    #[arg(long, conflicts_with = "cover")]
    no_cover: bool,
    /// Number the files 1..N in order and set the track total
    #[arg(long)]
    number: bool,
    /// Take titles, performers and album from a cue sheet, in track order
    #[arg(long, conflicts_with = "titles")]
    from_cue: Option<PathBuf>,
    /// Text file with one title per line, in track order; blank lines are skipped, and a line of
    /// just - leaves that file's title as it is
    #[arg(long)]
    titles: Option<PathBuf>,
    /// Remove fields that aren't given (and album art, unless --cover)
    #[arg(long)]
    clear: bool,
}

fn tag_inputs(files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let v = expand_inputs(files, tags::TAG_EXTENSIONS, false)?;
    if v.is_empty() {
        bail!("no taggable audio files found");
    }
    Ok(v)
}

fn tags_cmd(c: TagsCmd) -> Result<bool> {
    match c {
        TagsCmd::Show { files } => {
            let mut ok = true;
            for f in tag_inputs(&files)? {
                match tags::read(&f) {
                    Ok(t) if t.is_empty() => println!("{}: no tags", f.display()),
                    Ok(t) => print!("{}:\n{}", f.display(), tags::describe(&t)),
                    Err(e) => {
                        ok = false;
                        println!("FAILED  {}: {e:#}", f.display());
                    }
                }
            }
            Ok(ok)
        }
        TagsCmd::Copy { from, to } => {
            if !tags::supported(&from) || !tags::supported(&to) {
                bail!("both files must be in a format that holds tags");
            }
            tags::copy(&from, &to)?;
            println!("{} -> {}", from.display(), to.display());
            Ok(true)
        }
        TagsCmd::Remove { files } => each_tag_file(&tag_inputs(&files)?, |f, _| {
            tags::remove(f)?;
            Ok("tags removed".into())
        }),
        TagsCmd::Set(a) => tags_set(*a),
    }
}

fn each_tag_file(files: &[PathBuf], f: impl Fn(&Path, usize) -> Result<String>) -> Result<bool> {
    let mut ok = true;
    for (i, p) in files.iter().enumerate() {
        match f(p, i) {
            Ok(m) => println!("{}: {m}", p.display()),
            Err(e) => {
                ok = false;
                println!("FAILED  {}: {e:#}", p.display());
            }
        }
    }
    Ok(ok)
}

fn tags_set(a: TagSetArgs) -> Result<bool> {
    let files = tag_inputs(&a.files)?;
    let mut base = TagSet {
        title: a.title.clone(),
        artist: a.artist.clone(),
        album_artist: a.album_artist.clone(),
        album: a.album.clone(),
        date: a.date.clone(),
        track: a.track,
        track_total: a.tracks,
        disc: a.disc,
        disc_total: a.discs,
        genre: a.genre.clone(),
        comment: a.comment.clone(),
        ..Default::default()
    };
    for (k, v) in [
        ("VENUE", &a.venue),
        ("LOCATION", &a.location),
        ("SOURCE", &a.source),
        ("LINEAGE", &a.lineage),
        ("TAPER", &a.taper),
    ] {
        if let Some(v) = v {
            base.extra.push((k.into(), v.clone()));
        }
    }
    for kv in &a.fields {
        let (k, v) = kv.split_once('=').ok_or_else(|| anyhow!("--field needs KEY=VALUE, got {kv:?}"))?;
        if k.is_empty() {
            bail!("--field needs a key name: {kv:?}");
        }
        base.extra.push((k.trim().to_ascii_uppercase(), v.to_string()));
    }
    if let Some(c) = &a.cover {
        base.cover = Some(tags::Cover::from_file(c)?);
    }
    let sheet = a.from_cue.as_deref().map(cue::read).transpose()?;
    if let Some(s) = &sheet {
        if s.tracks.len() != files.len() {
            bail!("the cue sheet has {} tracks but {} files were given", s.tracks.len(), files.len());
        }
    }
    let titles: Option<Vec<String>> = match &a.titles {
        Some(p) => {
            let v = read_titles(p)?;
            if v.len() != files.len() {
                bail!("{} has {} titles but {} files were given", p.display(), v.len(), files.len());
            }
            Some(v)
        }
        None => None,
    };
    if a.title.is_some() && files.len() > 1 && titles.is_none() && sheet.is_none() {
        eprintln!("note: giving every file the same --title");
    }
    let mode = if a.clear { WriteMode::Replace } else { WriteMode::Merge };
    let n = files.len() as u32;
    each_tag_file(&files, |f, i| {
        let mut t = base.clone();
        if let Some(s) = &sheet {
            let c = tags::from_cue(s, i);
            t.title = t.title.or(c.title);
            t.artist = t.artist.or(c.artist);
            t.album = t.album.or(c.album);
            t.track = t.track.or(c.track);
            t.track_total = t.track_total.or(c.track_total);
        }
        if let Some(v) = &titles {
            // `-` in the file leaves this track's title as it is.
            if !v[i].is_empty() {
                t.title = Some(v[i].clone());
            }
        }
        if a.number {
            t.track = Some(i as u32 + 1);
            t.track_total = t.track_total.or(Some(n));
        }
        tags::write(f, &t, mode)?;
        if a.no_cover {
            tags::remove_cover(f)?;
        }
        Ok("tags written".into())
    })
}

/// The output spec, writing the input's own format unless -f was given.
fn spec_like_input(out: &OutArgs, f: &Path) -> Result<OutputSpec> {
    let fmt = audio::detect(f)?.output_format();
    Ok(out.spec(fmt))
}

// ---------------------------------------------------------------- process

fn db(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.1}")
    } else {
        "-inf".into()
    }
}

fn process_cmd(a: ProcessArgs) -> Result<bool> {
    use taper_core::effects::{self, ProcessOptions};
    let files = audio_inputs(&a.files)?;
    let opts = ProcessOptions {
        channels: a.channels.clone().map(|c| c.0),
        mixer: (!a.track.is_empty() || a.mono || a.combine)
            .then(|| taper_core::effects::Mixer { tracks: a.track.clone(), mono: a.mono }),
        recenter: a.recenter.map(|pct| taper_core::recenter::Recenter {
            amount: pct / 100.0,
            response: a.recenter_response,
            multiband: a.recenter_bands,
            mono_bass: a.mono_bass,
        }),
        width: a.width,
        rate: a.rate,
        sample: a.bits,
        fade_in: a.fade_in,
        fade_out: a.fade_out,
        fade_curve: a.fade_curve,
        eq: a.eq.clone(),
        plugins: a.plugin.iter().map(|p| plugin_slot(p)).collect::<Result<_>>()?,
        normalize: a.normalize,
        per_track: a.per_track,
        true_peak_ceiling: a.true_peak,
        gain_db: a.gain,
        dither: a.dither,
    };
    if opts.is_noop() {
        bail!(
            "nothing to do: give --fade-in, --fade-out, --eq, --track, --recenter, --width, --normalize, --true-peak, --gain, --channels, -r or -b"
        );
    }
    if a.dry_run {
        let r = effects::measure(&files, opts.channels.as_deref())?;
        println!("{:>8} {:>8} {:>8}  file", "LUFS", "peak", "TP");
        for (f, l, p, t) in &r.files {
            println!("{:>8} {:>8} {:>8}  {}", l.map_or("-".into(), db), db(*p), db(*t), f.display());
        }
        println!(
            "{:>8} {:>8} {:>8}  (all)",
            r.album_lufs.map_or("-".into(), db),
            db(r.album_peak),
            db(r.album_true_peak)
        );
        if opts.eq.is_empty() && opts.fade_in <= 0.0 && opts.fade_out <= 0.0 {
            println!("(levels before processing; run without -n to apply)");
        } else {
            println!("(levels before EQ and fades; run without -n to apply)");
        }
        return Ok(true);
    }
    let out = a.out.clone();
    let suffix = a.suffix.clone();
    let items: Vec<Vec<PathBuf>> =
        if a.combine { vec![files.clone()] } else { files.iter().map(|f| vec![f.clone()]).collect() };
    let suffix = if a.combine && suffix == "-processed" { "-mix".to_string() } else { suffix };
    let output = a.output.clone();
    let results = effects::process_items(
        &items,
        &opts,
        |f| {
            let mut spec = spec_like_input(&out, f).map_err(|e| taper_core::Error::msg(e.to_string()))?;
            // -o show.flac picks the format when -f isn't given.
            if let (None, Some(ext)) = (out.format, output.as_ref().and_then(|o| o.extension())) {
                if let Ok(fmt) = ext.to_string_lossy().parse::<OutputFormat>() {
                    spec.format = fmt;
                }
            }
            Ok(spec)
        },
        |f, spec| output.clone().unwrap_or_else(|| spec.path_for(f, &suffix)),
        |msg| {
            eprintln!("{msg}");
            Ok(())
        },
    )?;
    let mut ok = true;
    for r in &results {
        let mut notes = Vec::new();
        if r.gain_db != 0.0 {
            notes.push(format!("gain {:+.2} dB", r.gain_db));
        }
        if let Some(l) = r.lufs_after() {
            notes.push(format!("{l:.1} LUFS"));
        }
        if let Some(t) = r.true_peak_after() {
            notes.push(format!("{} dBTP", db(t)));
        }
        if r.faded_in {
            notes.push("faded in".into());
        }
        if r.faded_out {
            notes.push("faded out".into());
        }
        let input = if a.combine {
            files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(" + ")
        } else {
            r.input.display().to_string()
        };
        println!("{input} -> {}  {}", r.output.display(), notes.join(", "));
        if let Some(t) = r.true_peak_after() {
            let int_out = !opts.sample.is_some_and(|s| s.float);
            if t > 0.0 && int_out {
                eprintln!("  warning: peaks reach {t:+.1} dBTP and may clip; add --true-peak -1");
            }
        }
        // WAV and AIFF stay canonical (no tag chunks) for trading, whatever
        // the case of the name (-o show.WAV); Wave64, AU and CAF have no tags
        // TaperBench writes.
        if !a.no_tags && !taper_core::util::has_ext(&r.output, &["wav", "aif", "aiff", "w64", "au", "snd", "caf"]) {
            if let Err(e) = tags::copy(&r.input, &r.output) {
                eprintln!("  warning: tags not copied: {e}");
                ok = false;
            }
        }
    }
    Ok(ok)
}

/// The project `taper render` works on: the one given, or one made from
/// audio files and split points.
fn render_project(a: &RenderArgs) -> Result<taper_core::project::Project> {
    use taper_core::project::{Mark, Project, Recording, EXT};
    let is_project = |p: &PathBuf| taper_core::util::has_ext(p, &[EXT]);
    let from_files = !a.inputs.iter().any(is_project);
    let mut p = if !from_files {
        if a.inputs.len() > 1 {
            bail!("give one project file, or audio files, not both");
        }
        let only_files = [
            (a.side_by_side, "--side-by-side"),
            (a.channels.is_some(), "--channels"),
            (!a.at.is_empty() || a.points.is_some() || a.cue.is_some(), "--at, --points and --cue"),
        ];
        if let Some((_, what)) = only_files.iter().find(|(on, _)| *on) {
            bail!("{what} are for audio files; a project keeps its own (change them in the app)");
        }
        let (p, moved) = Project::open_moved(&a.inputs[0])?;
        let outside = p.files_outside(a.inputs[0].parent());
        if moved && !outside.is_empty() {
            // Saved in another folder: say which audio from elsewhere it uses.
            eprintln!(
                "warning: this project was saved in another folder, and its recording isn't in this one; using {}",
                outside.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", ")
            );
        }
        p
    } else {
        // Absolute, so the project saved with the tracks finds them from anywhere.
        let files: Vec<PathBuf> =
            audio_inputs(&a.inputs)?.into_iter().map(|f| std::path::absolute(&f).unwrap_or(f)).collect();
        let first = audio::info(&files[0])?;
        let fmt = first.format;
        let block = fmt.block_align() as u64;
        let mut p = Project {
            files: files.clone(),
            recording: if a.side_by_side {
                Recording { layout: files.iter().map(|f| vec![f.clone()]).collect(), channels: None }
            } else {
                Recording::joined(files.clone())
            },
            ..Default::default()
        };
        p.recording.channels = a.channels.clone().map(|c| c.0);
        let mut marks = vec![Mark::at(0)];
        let parse = |l: &str| parse_split_point(l, fmt).map(|b| b / block).map_err(|e| anyhow!(e));
        if let Some(c) = &a.cue {
            let sheet = cue::read(c)?;
            sheet.one_file().map_err(|e| anyhow!(e))?;
            let starts: Vec<u64> = sheet.split_points_for(&fmt).iter().map(|b| b / block).collect();
            marks = sheet
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| Mark {
                    frame: if i == 0 { 0 } else { starts.get(i - 1).copied().unwrap_or(0) },
                    // As in the app: every track takes the show's artist
                    // (the sheet's PERFORMER, below), not one of its own.
                    title: t.title.clone().unwrap_or_default(),
                    ..Default::default()
                })
                .collect();
            if let Some(perf) = &sheet.performer {
                p.show.artist = perf.clone();
            }
            if let Some(title) = &sheet.title {
                p.show.album = title.clone();
            }
        } else {
            let lines: Vec<String> = if let Some(f) = &a.points {
                let text = std::fs::read_to_string(f).with_context(|| f.display().to_string())?;
                text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
            } else {
                a.at.clone()
            };
            for l in lines {
                let frame = parse(&l)?;
                if frame > 0 {
                    marks.push(Mark::at(frame));
                }
            }
        }
        p.splits = marks;
        p
    };
    if a.start.is_some() || a.end.is_some() {
        let first = p.recording.first().ok_or_else(|| anyhow!("the project has no recording"))?;
        let fmt = audio::info(first)?.format;
        let block = fmt.block_align() as u64;
        let parse = |l: &str| parse_split_point(l, fmt).map(|b| b / block).map_err(|e| anyhow!(e));
        if let Some(s) = &a.start {
            p.trim.start = parse(s).context("--start")?;
        }
        if let Some(e) = &a.end {
            p.trim.end = Some(parse(e).context("--end")?);
        }
    }
    if !a.cut.is_empty() {
        let first = p.recording.first().ok_or_else(|| anyhow!("the project has no recording"))?;
        let fmt = audio::info(first)?.format;
        let block = fmt.block_align() as u64;
        let parse = |l: &str| parse_split_point(l, fmt).map(|b| b / block).map_err(|e| anyhow!(e));
        let mut marks = p.marks();
        for c in &a.cut {
            let (from, to) =
                c.split_once('-').ok_or_else(|| anyhow!("--cut {c}: give it as FROM-TO, e.g. 52:10-69:45"))?;
            let (from, to) = (parse(from.trim()).context("--cut")?, parse(to.trim()).context("--cut")?);
            if from >= to {
                bail!("--cut {c}: the set break must end after it starts");
            }
            let i = match marks.iter().position(|m| m.frame == to) {
                Some(i) => i,
                None => {
                    marks.push(Mark::at(to));
                    marks.sort_by_key(|m| m.frame);
                    marks.iter().position(|m| m.frame == to).unwrap_or(0)
                }
            };
            if i == 0 || from <= marks[i - 1].frame || from < p.trim.start {
                bail!("--cut {c}: a split (or the start trim) falls inside the set break; move or remove it");
            }
            marks[i].cut_from = Some(from);
        }
        p.splits = marks;
    }
    if let Some(t) = &a.titles {
        let names = read_titles(t)?;
        let mut marks = p.marks();
        for (m, n) in marks.iter_mut().zip(&names) {
            m.title = n.clone();
        }
        if names.len() > marks.len() {
            eprintln!("{}", extra_titles_warning(t, names.len(), marks.len()));
        }
        p.splits = marks;
    }
    let show = &mut p.show;
    for (field, v) in [
        (&mut show.artist, &a.artist),
        (&mut show.date, &a.date),
        (&mut show.venue, &a.venue),
        (&mut show.city, &a.city),
        (&mut show.abbr, &a.abbr),
        (&mut show.name_extra, &a.extra),
    ] {
        if let Some(v) = v {
            *field = v.clone();
        }
    }
    if let Some(c) = &a.cover {
        show.cover = Some(std::path::absolute(c).unwrap_or_else(|_| c.clone()));
    }
    for ph in &a.photos {
        let ph = std::path::absolute(ph).unwrap_or_else(|_| ph.clone());
        if show.cover.as_ref() != Some(&ph) && !show.photos.contains(&ph) {
            show.photos.push(ph);
        }
    }
    if show.abbr.trim().is_empty() && !show.artist.trim().is_empty() {
        // Your own list first; the core falls back to the built-in list
        // and the band's initials.
        if let Ok(store) = load_store() {
            if let Some((x, _)) = taper_core::bands::resolve_offline(&store, &show.artist) {
                show.abbr = x;
            }
        }
    }
    // From audio files, an info file is written once the show has a band
    // and a date (with --artist and --date), as the app's Render writes
    // one; without them it would say little.
    if from_files && (p.show.artist.trim().is_empty() || p.show.date.trim().is_empty()) {
        p.render.info = false;
    }
    let r = &mut p.render;
    if let Some(d) = &a.dir {
        // Saved absolute, so rendering the project again from another
        // folder writes to the same place.
        r.out_dir = Some(std::path::absolute(d).unwrap_or_else(|_| d.clone()));
    }
    if let Some(f) = a.format {
        if !taper_core::project::FORMATS.contains(&f) {
            bail!("render can't write {}", f.extension());
        }
        r.format = f.extension().into();
    }
    if let Some(b) = a.bits {
        r.bits = if b.float { format!("{}f", b.bits) } else { b.bits.to_string() };
    }
    if let Some(rate) = a.rate {
        r.rate = rate.to_string();
    }
    if let Some(d) = a.dither {
        r.dither = d;
    }
    if let Some(l) = a.flac_level {
        r.flac_level = l;
    }
    if let Some(m) = a.mp3 {
        r.mp3 = match m {
            taper_core::lossy::Mp3Mode::Vbr(q) => format!("V{q}"),
            taper_core::lossy::Mp3Mode::Cbr(k) => k.to_string(),
        };
    }
    if let Some(n) = &a.names {
        r.naming.file_names = n.clone();
    }
    if let Some(f) = &a.folder {
        r.naming.folder_names = f.clone();
    }
    r.naming.set_numbers |= a.set_numbers;
    r.md5 |= a.md5;
    r.ffp &= !a.no_ffp;
    r.cue |= a.write_cue;
    r.info &= !a.no_info;
    r.tags &= !a.no_tags;
    r.save_project &= !a.no_project;
    r.photos &= !a.no_photos;
    r.photos_full_size |= a.photos_full_size;
    r.photos_keep_location |= a.photos_keep_location;
    // Replacing files is asked for each time, with --force: a project
    // saved with it doesn't replace files on its next render.
    r.overwrite = a.force;
    if let Some(name) = &a.profile {
        p.profile = Some(name.clone());
    }
    // Options that don't apply to the format are kept in the project (for
    // rendering it again in a format they apply to) but take no effect:
    // say so when they were given here.
    let format = p.render.output_format();
    let mut unused = Vec::new();
    if format.is_lossy() && a.bits.is_some() {
        unused.push("-b");
    }
    if format.is_lossy() && a.dither.is_some() {
        unused.push("--dither");
    }
    if !format.has_rate_choice() && a.rate.is_some() {
        unused.push("-r (Opus always runs at 48 kHz, AAC at 44.1 or 48 kHz)");
    }
    if format != OutputFormat::Flac && a.flac_level.is_some() {
        unused.push("-l");
    }
    if format != OutputFormat::Mp3 && a.mp3.is_some() {
        unused.push("--mp3");
    }
    if !unused.is_empty() {
        eprintln!(
            "warning: {} {} not apply to {}",
            unused.join(", "),
            if unused.len() == 1 { "does" } else { "do" },
            format.label()
        );
    }
    Ok(p)
}

fn render_cmd(a: RenderArgs) -> Result<bool> {
    use taper_core::project::{self, Mark, Note};
    let p = render_project(&a)?;
    let store = load_store()?;
    let profile = match &p.profile {
        Some(name) => match store.get(name) {
            Some(pr) => Some(pr.clone()),
            None if a.profile.is_some() => bail!("no profile named {name:?} (see `taper profile list`)"),
            None => {
                eprintln!("warning: the project's profile {name:?} isn't saved on this computer");
                None
            }
        },
        None => store.default.as_deref().and_then(|n| store.get(n)).cloned(),
    };
    let folder = p.output_folder().ok_or_else(|| anyhow!("the project has no recording"))?;
    if a.dry_run {
        let rec_frames = taper_core::layout::track_frames(&p.recording.layout)?.into_iter().max().unwrap_or(0);
        let first = p.recording.first().ok_or_else(|| anyhow!("the project has no recording"))?;
        let src = audio::info(first)?.format;
        let len = |frames: u64| format_length(frames * src.block_align() as u64, src);
        for (i, t) in p.recording.layout.iter().enumerate() {
            let label =
                if p.recording.layout.len() > 1 { format!("recording track {}", i + 1) } else { "recording".into() };
            println!("{label}: {}", taper_core::layout::describe_track(t));
        }
        let opts = p.render_options().map_err(|e| anyhow!(e))?;
        let fmt = taper_core::render::output_format(&p.recording.layout, &opts)?;
        println!("writes:    {}", p.render.format_line(Some(fmt)).unwrap_or_default());
        println!("into:      {}", folder.display());
        let (errors, warnings) = taper_core::project::name_problems(&p.render.naming, &p.track_paths(&folder));
        for w in errors.iter().chain(&warnings) {
            println!("names:     {w}");
        }
        let marks = p.marks();
        // What the render itself would refuse, the dry run refuses too.
        if let Some(t) = &a.tracks {
            if let Some(bad) = t.0.iter().find(|&&i| i >= marks.len()) {
                bail!("there's no track {}: the show has {}", bad + 1, marks.len());
            }
            if t.0.is_empty() {
                bail!("no tracks picked to render");
            }
        }
        let show_end = p.trim.end_in(rec_frames);
        if p.trim.is_set(rec_frames) {
            println!("trimmed:   the show runs {} to {}", len(p.trim.start), len(show_end));
        }
        for (i, (m, path)) in marks.iter().zip(p.track_paths(&folder)).enumerate() {
            if let Some(c) = m.cut_from {
                println!("cut out:   a set break, {} to {}", len(c), len(m.frame));
            }
            let start = if i == 0 { m.frame.max(p.trim.start) } else { m.frame };
            let end = marks.get(i + 1).map_or(show_end, Mark::end_of_previous);
            let picked = a.tracks.as_ref().is_none_or(|t| t.0.contains(&i));
            println!(
                "{:>9}  {:>9}  {}{}",
                len(start),
                len(end.saturating_sub(start)),
                path.file_name().unwrap_or_default().to_string_lossy(),
                if !picked {
                    "  (not picked)"
                } else if path.exists() && !p.render.overwrite {
                    "  (already there: --force replaces it)"
                } else {
                    ""
                }
            );
        }
        let r = &p.render;
        let mut also = Vec::new();
        for (on, what) in [
            (r.tags && r.output_format().holds_tags(), "tags"),
            (r.ffp && r.output_format() == OutputFormat::Flac, ".ffp"),
            (r.md5, ".md5"),
            (r.cue, "cue sheet"),
            (r.info, "info file"),
            (r.save_project, "project file"),
        ] {
            if on {
                also.push(what);
            }
        }
        println!("also:      {}", if also.is_empty() { "nothing".to_string() } else { also.join(", ") });
        if r.photos && a.tracks.is_none() {
            let stem = p.side_stem(&folder);
            for (from, dest) in
                taper_core::upload::photos::show_photo_plan(&folder, &stem, p.show.cover.as_deref(), &p.show.photos)
            {
                match dest {
                    Ok(d) => println!(
                        "photo:     {} from {}{}",
                        d.file_name().unwrap_or_default().to_string_lossy(),
                        from.display(),
                        if d.exists() && !r.overwrite { "  (already there: --force replaces it)" } else { "" }
                    ),
                    Err(e) => println!("photo:     {}: {e}", from.display()),
                }
            }
        }
        if let Some(pr) = &profile {
            println!("profile:   {}", pr.name);
        }
        if let Some(e) = errors.first() {
            bail!("{e}");
        }
        return Ok(true);
    }
    // The progress line counts audio at the output rate.
    let rate = p
        .render_options()
        .ok()
        .and_then(|o| taper_core::render::output_format(&p.recording.layout, &o).ok())
        .map_or(0, |f| f.sample_rate);
    let tracks = p.marks().len();
    let line = std::cell::RefCell::new(ProgressLine::new());
    let mut phase = None;
    let only = a.tracks.as_ref().map(|t| t.0.as_slice());
    let rep = project::render_tracks(
        &p,
        profile.as_ref(),
        only,
        |n| match n {
            Note::Step(m) => line.borrow_mut().note(&m),
            Note::Done(m) => {
                line.borrow_mut().end_line();
                println!("{m}")
            }
            Note::Failed(m) => line.borrow_mut().note(&format!("warning: {m}")),
        },
        |ph, done, total| {
            let mut l = line.borrow_mut();
            if phase != Some(ph) {
                phase = Some(ph);
                // The render's own notes already say what each step writes.
                l.name(&match ph {
                    taper_core::render::Phase::Measuring => "Measuring levels (pass 1 of 2)".to_string(),
                    taper_core::render::Phase::Writing(i) => format!("Writing track {} of {tracks}", i + 1),
                    taper_core::render::Phase::Passing(i) => {
                        format!("Passing track {} of {tracks} (not picked)", i + 1)
                    }
                    taper_core::render::Phase::Cutting(i) => {
                        format!("Passing the set break cut out before track {}", i + 1)
                    }
                });
            }
            l.update(if rate > 0 { Unit::Frames(rate) } else { Unit::Steps }, done, total);
            Ok(())
        },
    );
    line.borrow_mut().finish();
    let rep = rep.map_err(|e| {
        let e = anyhow!(e);
        if e.to_string().ends_with("already exists") {
            e.context("tracks are already in the output folder; add --force to replace them, or use --dir")
        } else {
            e
        }
    })?;
    eprintln!("{} track(s) written to {}", rep.tracks.len(), rep.folder.display());
    Ok(rep.ok)
}

/// "NAME|PARAM=VALUE|..." into a plugin slot (PARAM by name or ID, VALUE 0-1).
fn plugin_slot(spec: &str) -> Result<taper_core::plugins::PluginSlot> {
    use taper_core::plugins;
    let mut parts = spec.split('|').map(str::trim);
    let name = parts.next().unwrap_or_default();
    let info = plugins::find(name, &[])?;
    let mut slot = plugins::PluginSlot::new(info);
    let sets: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    if !sets.is_empty() {
        let params = plugins::load(&slot.plugin)?.params();
        for s in sets {
            let (k, v) = s.split_once('=').ok_or_else(|| anyhow::anyhow!("plugin setting {s:?} needs PARAM=VALUE"))?;
            let v: f64 = v.trim().parse().map_err(|_| anyhow::anyhow!("bad value in {s:?} (use 0 to 1)"))?;
            if !(0.0..=1.0).contains(&v) {
                bail!("value in {s:?} must be between 0 and 1");
            }
            let k = k.trim();
            let p =
                params.iter().find(|p| p.name.eq_ignore_ascii_case(k) || p.id.to_string() == k).ok_or_else(|| {
                    anyhow::anyhow!("{} has no parameter {k:?} (see `taper plugins params`)", slot.plugin.name)
                })?;
            slot.params.push((p.id, v));
        }
    }
    Ok(slot)
}

fn plugins_cmd(c: PluginsCmd) -> Result<bool> {
    use taper_core::plugins;
    match c {
        PluginsCmd::List { path } => {
            let (list, failed) = plugins::scan(&path);
            for p in &list {
                // Audio Units have no file of their own: show their ID.
                let place =
                    if p.format == plugins::Format::AudioUnit { p.id.clone() } else { p.path.display().to_string() };
                println!("{:<32} {:<20} {:<5} {}", p.name, p.vendor, p.format.name(), place);
            }
            for (p, e) in &failed {
                eprintln!("skipped {}: {e}", p.display());
            }
            if list.is_empty() {
                println!("No effect plugins found. Folders searched:");
                print_plugin_folders();
            }
            Ok(true)
        }
        PluginsCmd::Folders => {
            print_plugin_folders();
            Ok(true)
        }
        PluginsCmd::AddFolder { folder } => {
            if plugins::add_user_dir(&folder)? {
                println!("Added {}; plugins there are found from now on.", folder.display());
            } else {
                println!("{} is already searched.", folder.display());
            }
            Ok(true)
        }
        PluginsCmd::RemoveFolder { folder } => {
            if plugins::remove_user_dir(&folder)? {
                println!("Removed {}.", folder.display());
                Ok(true)
            } else {
                eprintln!("{} isn't one of your plugin folders (see `taper plugins folders`).", folder.display());
                Ok(false)
            }
        }
        PluginsCmd::Params { plugin } => {
            let info = plugins::find(&plugin, &[])?;
            let p = plugins::load(&info)?;
            println!("{info}");
            println!("{:>8}  {:<28} {:>7}  shown as", "ID", "name", "value");
            for pi in p.params().iter().filter(|p| !p.hidden) {
                let v = p.param(pi.id);
                println!("{:>8}  {:<28} {:>7.3}  {}", pi.id, pi.name, v, p.param_text(pi.id, v));
            }
            Ok(true)
        }
    }
}

/// Every folder searched for plugins, format by format, marking the ones
/// the person added and the ones that aren't on this computer.
fn print_plugin_folders() {
    use taper_core::plugins;
    let yours = plugins::user_dirs();
    let mut formats = vec![plugins::Format::Vst3, plugins::Format::Clap, plugins::Format::Vst2];
    if cfg!(target_os = "macos") {
        formats.push(plugins::Format::AudioUnit);
    }
    for f in formats {
        for d in plugins::default_dirs(f) {
            let note = if yours.contains(&d) {
                "  (yours)"
            } else if !d.is_dir() {
                "  (not on this computer)"
            } else {
                ""
            };
            println!("  {:<5} {}{note}", f.name(), d.display());
        }
    }
}

fn levels_cmd(files: &[PathBuf], channels: Option<&[usize]>) -> Result<bool> {
    let files = audio_inputs(files)?;
    let r = taper_core::effects::measure(&files, channels)?;
    println!("{:>8} {:>8} {:>8}  file", "LUFS", "peak", "TP");
    for (f, l, p, t) in &r.files {
        println!("{:>8} {:>8} {:>8}  {}", l.map_or("-".into(), db), db(*p), db(*t), f.display());
    }
    if r.files.len() > 1 {
        println!(
            "{:>8} {:>8} {:>8}  (all)",
            r.album_lufs.map_or("-".into(), db),
            db(r.album_peak),
            db(r.album_true_peak)
        );
    }
    Ok(true)
}

fn clips_cmd(files: &[PathBuf], list: bool) -> Result<bool> {
    use taper_core::clip;
    let files = audio_inputs(files)?;
    let mut clean = true;
    for f in &files {
        let Some(r) = clip::scan(f, |_| true)? else { continue };
        clean &= !r.is_clipped();
        println!("{}: {}", f.display(), r.verdict());
        println!("  {:>3} {:>7} {:>7} {:>11} {:>7} {:>9}", "ch", "peak", "TP", "full-scale", "clips", "TP overs");
        for (c, ch) in r.channels.iter().enumerate() {
            println!(
                "  {:>3} {:>7} {:>7} {:>11} {:>7} {:>9}",
                c + 1,
                db(ch.peak_db()),
                db(ch.true_peak_db()),
                ch.full_scale,
                ch.clips,
                ch.overs
            );
        }
        if list {
            let rate = r.format.sample_rate.max(1) as u64;
            for e in &r.events {
                let cs = e.start * 100 / rate;
                let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
                println!("  {h}:{m:02}:{s:02}.{c:02}  ch {:>2}  {} samples  (frame {})", e.channel + 1, e.len, e.start);
            }
            if r.truncated {
                println!("  (only the first {} clips are listed)", clip::MAX_EVENTS);
            }
        }
    }
    Ok(clean)
}

fn polywav_cmd(c: PolywavCmd) -> Result<bool> {
    use taper_core::polywav;
    match c {
        PolywavCmd::Info { files } => {
            for f in audio_inputs(&files)? {
                let info = audio::open(&f)?.format();
                let names = polywav::track_names(&f).unwrap_or_default();
                let levels = polywav::channel_levels(&f)?;
                println!("{}: {}", f.display(), info);
                for (c, l) in levels.iter().enumerate() {
                    let name = names.iter().find(|(i, _)| *i == c).map_or("", |(_, n)| n.as_str());
                    println!(
                        "  {:>3}  {:<20} peak {:>6} dBFS  rms {:>6} dBFS",
                        c + 1,
                        name,
                        db(l.peak_db),
                        db(l.rms_db)
                    );
                }
            }
            Ok(true)
        }
        PolywavCmd::Split { files, channels, group, out } => each_file(&files, |f| {
            let ch = audio::open(f)?.format().channels as usize;
            let mut groups: Vec<Vec<usize>> = match (&channels, group.is_empty()) {
                (Some(c), _) => c.0.iter().map(|&c| vec![c]).collect(),
                (None, true) => (0..ch).map(|c| vec![c]).collect(),
                (None, false) => Vec::new(),
            };
            groups.extend(group.iter().map(|g| g.0.clone()));
            let spec = spec_like_input(&out, f)?;
            let made = polywav::split(f, &groups, &spec)?;
            Ok(made.iter().map(|p| format!("-> {}", p.display())).collect::<Vec<_>>().join("\n  "))
        }),
    }
}

// ---------------------------------------------------------------- replaygain

fn replaygain_cmd(files: &[PathBuf], dry_run: bool, no_album: bool) -> Result<bool> {
    use taper_core::dsp;
    let files = audio_inputs(files)?;
    // Album gain covers each folder's files together.
    let mut folders: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for f in files {
        let dir = f.parent().map(Path::to_path_buf).unwrap_or_default();
        match folders.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, v)) => v.push(f),
            None => folders.push((dir, vec![f])),
        }
    }
    let mut ok = true;
    for (_, group) in folders {
        let scans: Vec<(PathBuf, Result<dsp::Loudness>)> =
            group.iter().map(|f| (f.clone(), ops::loudness(f).map_err(Into::into))).collect();
        let good: Vec<&dsp::Loudness> = scans.iter().filter_map(|(_, r)| r.as_ref().ok()).collect();
        let album = if no_album {
            None
        } else {
            dsp::integrated(good.iter().copied()).map(|l| {
                let peak = good.iter().fold(0f32, |m, t| m.max(t.peak));
                (l, dsp::replaygain_db(l), peak)
            })
        };
        for (f, r) in &scans {
            let res = (|| -> Result<String> {
                let t = match r {
                    Ok(t) => t,
                    Err(e) => bail!("{e:#}"),
                };
                let Some(l) = dsp::integrated([t]) else {
                    bail!("too short or silent to measure");
                };
                let gain = dsp::replaygain_db(l);
                let mut msg = format!("{l:6.1} LUFS  track {gain:+6.2} dB  peak {:.6}", t.peak);
                if let Some((al, ag, _)) = album {
                    msg += &format!("  album {ag:+6.2} dB ({al:.1} LUFS)");
                }
                if !dry_run {
                    if !tags::supported(f) {
                        bail!("{msg}: this format has no tags to hold ReplayGain");
                    }
                    let set = tags::replaygain_tags(gain, t.peak, album.map(|(_, g, p)| (g, p)));
                    tags::write(f, &set, WriteMode::Merge)?;
                }
                Ok(msg)
            })();
            match res {
                Ok(m) => println!("{}: {m}", f.display()),
                Err(e) => {
                    ok = false;
                    println!("FAILED  {}: {e:#}", f.display());
                }
            }
        }
    }
    Ok(ok)
}

// ---------------------------------------------------------------- profiles

#[derive(Subcommand)]
enum ProfileCmd {
    /// List saved profiles
    List,
    /// Show one profile (API keys are hidden)
    Show { name: Option<String> },
    /// Create or update a profile; only the options given change
    Set(Box<ProfileSetArgs>),
    /// Delete a profile
    Remove { name: String },
    /// Print where profiles are stored
    Path,
}

#[derive(Args)]
struct ProfileSetArgs {
    name: String,
    /// Name or handle shown as "Taper:"
    #[arg(long)]
    taper: Option<String>,
    #[arg(long)]
    email: Option<String>,
    /// Recording chain, e.g. "Schoeps MK4 (ORTF) > Sound Devices MixPre-6"
    #[arg(long)]
    source: Option<String>,
    /// Transfer chain, e.g. "SD card > TaperBench (FLAC 8)"
    #[arg(long)]
    lineage: Option<String>,
    /// Shown as "Transfer:" when someone else transfers
    #[arg(long)]
    transfer: Option<String>,
    /// Notes added to every info file
    #[arg(long)]
    notes: Option<String>,
    /// Folder name parts after the date, comma separated (e.g. aud,schoeps)
    #[arg(long, value_delimiter = ',')]
    folder_tags: Option<Vec<String>>,
    /// Your setlist.fm API key (free at https://api.setlist.fm)
    #[arg(long)]
    setlistfm_key: Option<String>,
    /// Your phish.net API key (free at https://api.phish.net/keys)
    #[arg(long)]
    phishnet_key: Option<String>,
    /// Make this the default profile
    #[arg(long)]
    default: bool,
}

fn describe_profile(p: &Profile, is_default: bool) -> String {
    let mut s = format!("{}{}\n", p.name, if is_default { " (default)" } else { "" });
    let mut line = |k: &str, v: &Option<String>| {
        if let Some(v) = v {
            s.push_str(&format!("  {k:<14}{v}\n"));
        }
    };
    line("Taper:", &p.taper);
    line("Email:", &p.email);
    line("Source:", &p.source);
    line("Lineage:", &p.lineage);
    line("Transfer:", &p.transfer);
    line("Notes:", &p.notes);
    line("Folder tags:", &(!p.folder_tags.is_empty()).then(|| p.folder_tags.join(".")));
    let hidden = |k: &Option<String>| k.as_ref().map(|_| "(set)".to_string());
    line("setlist.fm:", &hidden(&p.setlistfm_key));
    line("phish.net:", &hidden(&p.phishnet_key));
    s
}

fn profile_cmd(c: ProfileCmd) -> Result<bool> {
    let mut store = load_store()?;
    match c {
        ProfileCmd::List => {
            if store.profiles.is_empty() {
                println!("No profiles yet. Create one with `taper profile set NAME --taper ... --source ...`.");
            }
            for p in &store.profiles {
                let d = store.default.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(&p.name));
                println!("{}{}", p.name, if d { " (default)" } else { "" });
            }
        }
        ProfileCmd::Show { name } => {
            let p = store.pick(name.as_deref())?.ok_or_else(|| anyhow!("no default profile; name one"))?;
            let d = store.default.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(&p.name));
            print!("{}", describe_profile(p, d));
        }
        ProfileCmd::Set(a) => {
            let mut p = store.get(&a.name).cloned().unwrap_or(Profile { name: a.name.clone(), ..Default::default() });
            let set = |slot: &mut Option<String>, v: Option<String>| {
                if let Some(v) = v {
                    *slot = if v.is_empty() { None } else { Some(v) };
                }
            };
            set(&mut p.taper, a.taper);
            set(&mut p.email, a.email);
            set(&mut p.source, a.source);
            set(&mut p.lineage, a.lineage);
            set(&mut p.transfer, a.transfer);
            set(&mut p.notes, a.notes);
            set(&mut p.setlistfm_key, a.setlistfm_key);
            set(&mut p.phishnet_key, a.phishnet_key);
            if let Some(t) = a.folder_tags {
                p.folder_tags = t.into_iter().filter(|t| !t.is_empty()).collect();
            }
            let name = p.name.clone();
            store.upsert(p);
            if a.default || store.profiles.len() == 1 {
                store.default = Some(name.clone());
            }
            store.save()?;
            println!("Saved profile {name:?}.");
        }
        ProfileCmd::Remove { name } => {
            if !store.remove(&name) {
                bail!("no profile named {name:?}");
            }
            store.save()?;
            println!("Removed profile {name:?}.");
        }
        ProfileCmd::Path => println!("{}", taper_core::profile::store_path()?.display()),
    }
    Ok(true)
}

fn setlist_options(
    store: &Store,
    profile: Option<&str>,
    only: Option<String>,
    refresh: bool,
) -> Result<SetlistOptions> {
    Ok(SetlistOptions { keys: Keys::from_profile(store.pick(profile)?), only, refresh, no_cache: false, user: None })
}

fn print_setlist(s: &setlists::Setlist) {
    if s.guessed {
        println!("(Read from a page TaperBench doesn't know: check it against the page.)\n");
    }
    let artist = if s.artist.is_empty() { "Unknown artist" } else { &s.artist };
    println!("{artist} - {}", s.date);
    for v in [&s.venue, &s.city, &s.tour].into_iter().flatten() {
        println!("{v}");
    }
    for set in &s.sets {
        if set.name.trim().is_empty() {
            println!();
        } else {
            println!("\n{}:", set.name);
        }
        for so in &set.songs {
            let mut l = so.name.clone();
            if let Some(c) = &so.cover_of {
                l += &format!(" ({c} cover)");
            }
            if let Some(g) = &so.guest {
                l += &format!(" (with {g})");
            }
            if so.segue {
                l += " >";
            }
            println!("  {l}");
        }
    }
    let notes = infofile::setlist_notes(s);
    if !notes.is_empty() {
        println!("\nNotes:");
        for n in notes {
            println!("  {n}");
        }
    }
    println!("\nSource: {} ({})", s.source, s.url);
}

#[allow(clippy::too_many_arguments)] // one per command-line option
fn setlist_cmd(
    artist: Option<String>,
    date: Option<String>,
    url: Option<String>,
    source: Option<String>,
    refresh: bool,
    list: bool,
    nearby: Option<u32>,
    profile: Option<&str>,
) -> Result<bool> {
    if list {
        for s in setlists::sources() {
            let covers = if s.artists.is_empty() { "any artist".to_string() } else { s.artists[0].to_string() };
            let key = s.key.map_or(String::new(), |k| format!("  (your free API key: {})", k.signup_url()));
            println!("{}", format!("{:<14}{:<22}{:<34}{key}", s.id, s.name, covers).trim_end());
        }
        let mine = setlists::user::load();
        if !mine.sources.is_empty() {
            println!(
                "\nYour sources ({}):",
                setlists::user::path().map(|p| p.display().to_string()).unwrap_or_default()
            );
            for s in &mine.sources {
                let covers = s.artists.first().cloned().unwrap_or_else(|| "any artist".into());
                let how = match s.kind {
                    setlists::user::UserKind::Songfish => "looked up".to_string(),
                    setlists::user::UserKind::Link => format!("open {}", s.site.trim()),
                };
                let off = if s.enabled { "" } else { "  (off)" };
                println!("{}", format!("{:<26} {:<26} {:<24} {how}{off}", s.id(), s.name, covers).trim_end());
            }
        }
        if !mine.turned_off.is_empty() {
            println!("\nTurned off in your sources file: {}", mine.turned_off.join(", "));
        }
        for p in &mine.problems {
            eprintln!("note: {p}");
        }
        println!("\nAny other site's show page can be read with --url (a best guess to check).");
        return Ok(true);
    }
    let store = load_store()?;
    let opts = setlist_options(&store, profile, source, refresh)?;
    if let Some(url) = url {
        let (s, report) = setlists::from_url(&opts, &url)?;
        for l in report.lines {
            eprintln!("{l}");
        }
        print_setlist(&s);
        return Ok(true);
    }
    let (artist, date) = (artist.unwrap_or_default(), date.unwrap_or_default());
    let date = ShowDate::parse(&date).ok_or_else(|| anyhow!("can't read the date {date:?}"))?;
    let (found, report) = setlists::lookup(&opts, &artist, date)?;
    for l in report.lines {
        eprintln!("{l}");
    }
    match found {
        Some(s) => {
            print_setlist(&s);
            Ok(true)
        }
        None => {
            println!("No setlist found for {artist} on {date}.");
            // Sites TaperBench doesn't read itself: the user opens them.
            let links = setlists::browser_links(&setlists::user::load(), &artist, Some(date));
            if !links.is_empty() {
                println!("\nLook in your browser (copy the setlist, or paste the description into the app):");
                for l in links {
                    println!("  {:<24} {}", l.name, l.url);
                }
            }
            let Some(days) = nearby.filter(|d| *d > 0) else { return Ok(false) };
            let (found, report) = setlists::lookup_nearby(&opts, &artist, date, days)?;
            for l in report.lines {
                eprintln!("{l}");
            }
            match found {
                Some(s) => {
                    println!(
                        "\nThe nearest show found, on {} (not yours: many bands play much the same set night \
                         after night, so listen for these songs in your recording):\n",
                        s.date
                    );
                    print_setlist(&s);
                }
                None => println!("Nothing within {days} days either side either."),
            }
            Ok(false)
        }
    }
}

// ---------------------------------------------------------------- abbreviations

/// Resolve an abbreviation, going online if asked; prints where it came from.
fn resolve_abbr(store: &Store, band: &str, online_ok: bool) -> Result<(String, &'static str)> {
    let (a, src, notes) = taper_core::bands::resolve(store, band, online_ok);
    for n in notes {
        eprintln!("note: {n}");
    }
    Ok((a, src.label()))
}

fn abbr_cmd(band: &str, online_ok: bool, set: Option<String>) -> Result<bool> {
    let mut store = load_store()?;
    if let Some(a) = set {
        let a = naming::sanitize(&a).to_lowercase();
        if a.is_empty() {
            bail!("the abbreviation needs letters or digits");
        }
        store.abbreviations.insert(band.to_string(), a.clone());
        store.save()?;
        println!("{band}: {a} (saved to your list)");
        return Ok(true);
    }
    let (a, src) = resolve_abbr(&store, band, online_ok)?;
    println!("{band}: {a} ({src})");
    Ok(true)
}

// ---------------------------------------------------------------- info files

#[derive(Args)]
struct InfoArgs {
    /// Show folder
    folder: PathBuf,
    #[arg(short = 'p', long)]
    profile: Option<String>,
    #[arg(long)]
    artist: Option<String>,
    /// Show date, e.g. 1977-05-08 (default: from tags or file names)
    #[arg(long)]
    date: Option<String>,
    #[arg(long)]
    venue: Option<String>,
    /// City, e.g. "Ithaca, NY"
    #[arg(long)]
    city: Option<String>,
    #[arg(long)]
    source: Option<String>,
    #[arg(long)]
    lineage: Option<String>,
    #[arg(long)]
    taper: Option<String>,
    #[arg(long)]
    transfer: Option<String>,
    /// A notes line (repeatable)
    #[arg(long = "note")]
    notes: Vec<String>,
    /// Don't look up the setlist online
    #[arg(long)]
    no_setlist: bool,
    /// Take the setlist from this show page (any site) instead of looking it up
    #[arg(long, conflicts_with = "no_setlist")]
    setlist_url: Option<String>,
    /// Look the setlist up on this site only (see `taper setlist --sources`)
    #[arg(long)]
    setlist_source: Option<String>,
    /// Use setlist song titles even when the files already have titles
    #[arg(long)]
    setlist_titles: bool,
    /// Also write titles, venue and so on into the files' tags
    #[arg(long)]
    write_tags: bool,
    /// Include the folder's .ffp/.md5/.st5 checksum files
    #[arg(long)]
    checksums: bool,
    /// Output file (default: FOLDER/<folder name>.txt)
    #[arg(short = 'o', long)]
    output: Option<PathBuf>,
    /// Print instead of writing a file
    #[arg(long)]
    stdout: bool,
    /// Replace an existing info file
    #[arg(long)]
    force: bool,
}

fn infofile_cmd(a: InfoArgs) -> Result<bool> {
    let store = load_store()?;
    let profile = store.pick(a.profile.as_deref())?;
    let files = audio_inputs(std::slice::from_ref(&a.folder))?;
    let mut info = infofile::gather(&files)?;
    // Command-line values win over the files, which win over the profile.
    let over = |slot: &mut Option<String>, v: &Option<String>| {
        if v.is_some() {
            slot.clone_from(v);
        }
    };
    over(&mut info.artist, &a.artist);
    over(&mut info.venue, &a.venue);
    over(&mut info.city, &a.city);
    over(&mut info.source, &a.source);
    over(&mut info.lineage, &a.lineage);
    over(&mut info.taper, &a.taper);
    over(&mut info.transfer, &a.transfer);
    if let Some(d) = &a.date {
        info.date = Some(ShowDate::parse(d).ok_or_else(|| anyhow!("can't read the date {d:?}"))?);
    }
    info.notes.extend(a.notes.iter().cloned());
    if let Some(p) = profile {
        info.apply_profile(p);
    }
    if !a.no_setlist {
        let opts = setlist_options(&store, a.profile.as_deref(), a.setlist_source.clone(), false)?;
        let found = match (&a.setlist_url, &info.artist, info.date) {
            (Some(url), _, _) => setlists::from_url(&opts, url).map(|(s, r)| (Some(s), r)),
            (None, Some(artist), Some(date)) => setlists::lookup(&opts, artist, date),
            _ => {
                eprintln!("note: no artist or date known, so no setlist lookup");
                Ok((None, Default::default()))
            }
        };
        match found {
            Ok((s, report)) => {
                for l in report.lines {
                    eprintln!("setlist: {l}");
                }
                if let Some(s) = s {
                    let (n, site, guessed) = (s.song_count(), s.source.clone(), s.guessed);
                    if guessed {
                        eprintln!("setlist: read from a page TaperBench doesn't know; check it in the info file");
                    }
                    if info.apply_setlist(s, a.setlist_titles) {
                        eprintln!("{site}: {n} songs matched to the tracks");
                    } else {
                        eprintln!("{site}: {n} songs for {} tracks; listed separately", info.tracks.len());
                    }
                }
            }
            Err(e) => eprintln!("warning: setlist lookup failed: {e:#}"),
        }
    }
    if a.checksums {
        let mut found: Vec<PathBuf> = std::fs::read_dir(&a.folder)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| taper_core::util::has_ext(p, &["ffp", "md5", "st5"]))
            .collect();
        natural_sort_paths(&mut found);
        for p in found {
            let text = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
            info.checksums.push((p.file_name().unwrap_or_default().to_string_lossy().into_owned(), text));
        }
    }
    let text = info.render();
    if a.write_tags {
        for t in &info.tracks {
            if !tags::supported(&t.path) {
                continue;
            }
            let mut set = TagSet {
                title: t.title.clone(),
                artist: info.artist.clone(),
                album: match (&info.date, &info.venue) {
                    (Some(d), Some(v)) => Some(format!("{d} {v}")),
                    (Some(d), None) => Some(d.long()),
                    _ => None,
                },
                date: info.date.map(|d| d.long()),
                track: Some(t.track),
                disc: t.disc,
                ..Default::default()
            };
            for (k, v) in [
                ("VENUE", &info.venue),
                ("LOCATION", &info.city),
                ("SOURCE", &info.source),
                ("LINEAGE", &info.lineage),
                ("TAPER", &info.taper),
            ] {
                if let Some(v) = v {
                    set.extra.push((k.into(), v.clone()));
                }
            }
            if let Err(e) = tags::write(&t.path, &set, WriteMode::Merge) {
                eprintln!("warning: tags not written to {}: {e:#}", t.path.display());
            }
        }
    }
    if a.stdout {
        print!("{text}");
        return Ok(true);
    }
    let out = a.output.unwrap_or_else(|| infofile::default_path(&a.folder));
    if out.exists() && !a.force {
        bail!("{} already exists (use --force to replace it)", out.display());
    }
    taper_core::util::write_file_new_or_replacing(&out, a.force, text.as_bytes())?;
    println!("Wrote {}", out.display());
    Ok(true)
}

// ---------------------------------------------------------------- naming

#[derive(Args)]
struct NameArgs {
    /// Show folder
    folder: PathBuf,
    /// Band name (default: from tags)
    #[arg(long)]
    artist: Option<String>,
    /// Abbreviation to use (default: looked up from the band name)
    #[arg(long)]
    abbr: Option<String>,
    /// Show date: 1977-05-08, 1977/05/08 or 5/8/77 (default: from tags or file names)
    #[arg(long)]
    date: Option<String>,
    /// Folder name parts after the date, comma separated (default: from the profile)
    #[arg(long, value_delimiter = ',')]
    folder_tags: Option<Vec<String>>,
    #[arg(short = 'p', long)]
    profile: Option<String>,
    /// Write tracks as gd77-05-08d1t01 instead of gd1977-05-08d1t01
    #[arg(long)]
    two_digit_year: bool,
    /// Number tracks t01, t02... with no disc
    #[arg(long)]
    no_disc: bool,
    /// Ask the Live Music Archive for the abbreviation when needed
    #[arg(long)]
    online: bool,
    /// Also rename the folder
    #[arg(long)]
    rename_folder: bool,
    /// Show the new names without renaming
    #[arg(short = 'n', long)]
    dry_run: bool,
}

fn name_cmd(a: NameArgs) -> Result<bool> {
    let store = load_store()?;
    let profile = store.pick(a.profile.as_deref())?;
    let files = audio_inputs(std::slice::from_ref(&a.folder))?;
    let info = infofile::gather(&files)?;
    let artist = a.artist.clone().or(info.artist.clone());
    let abbr = match (&a.abbr, &artist) {
        (Some(x), _) => x.clone(),
        (None, Some(band)) => {
            let (x, src) = resolve_abbr(&store, band, a.online)?;
            eprintln!("abbreviation: {x} ({src})");
            x
        }
        (None, None) => bail!("no band name in the tags; give --artist or --abbr"),
    };
    let date = match &a.date {
        Some(d) => Some(ShowDate::parse(d).ok_or_else(|| anyhow!("can't read the date {d:?}"))?),
        None => info.date,
    }
    .ok_or_else(|| anyhow!("no date in the tags or file names; give --date"))?;
    let show = ShowName {
        abbr,
        date: Some(date),
        tags: a.folder_tags.clone().unwrap_or_else(|| profile.map(|p| p.folder_tags.clone()).unwrap_or_default()),
        year_style: if a.two_digit_year { YearStyle::Two } else { YearStyle::Four },
    };
    let mut plan = Vec::new();
    for t in &info.tracks {
        let disc = if a.no_disc { None } else { Some(t.disc.unwrap_or(1)) };
        let mut dest = t.path.with_file_name(show.track(disc, t.track));
        if let Some(ext) = t.path.extension() {
            dest.set_extension(ext.to_string_lossy().to_lowercase());
        }
        plan.push((t.path.clone(), dest));
    }
    let mut seen = std::collections::HashSet::new();
    for (_, d) in &plan {
        if !seen.insert(d.clone()) {
            bail!("two files would be named {} (check the disc and track numbers)", d.display());
        }
        // A name that only changes case is the same file on macOS and
        // Windows, not a collision.
        if d.exists() && !plan.iter().any(|(s, _)| s == d || taper_core::util::same_file(s, d)) {
            bail!("{} already exists", d.display());
        }
    }
    for (s, d) in &plan {
        println!("{} -> {}", s.display(), d.file_name().unwrap_or_default().to_string_lossy());
    }
    let folder_name = show.folder();
    let issues = naming::check_identifier(&folder_name);
    if !issues.is_empty() {
        eprintln!("warning: folder name {folder_name}: {}", issues.join("; "));
    }
    let new_folder = a.folder.canonicalize()?.with_file_name(&folder_name);
    if a.rename_folder {
        println!("{} -> {}", a.folder.display(), folder_name);
    } else {
        println!("Suggested folder name: {folder_name}");
    }
    if a.dry_run {
        return Ok(true);
    }
    ops::rename_apply(&plan)?;
    if a.rename_folder && new_folder != a.folder.canonicalize()? {
        if new_folder.exists() && !taper_core::util::same_file(&new_folder, &a.folder) {
            bail!("{} already exists", new_folder.display());
        }
        std::fs::rename(&a.folder, &new_folder).with_context(|| format!("renaming {}", a.folder.display()))?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Third review, RUN-4: `render`, `split` and `tags` read a titles file
    /// the same way.
    #[test]
    fn titles_files_skip_blank_lines() {
        assert_eq!(titles_from("\u{feff}Intro\r\n\r\n  Song >  \n-\n\nLast\n\n"), ["Intro", "Song >", "", "Last"]);
        assert_eq!(titles_from(""), Vec::<String>::new());
        assert_eq!(
            extra_titles_warning(Path::new("songs.txt"), 4, 3),
            "warning: songs.txt has 4 names for 3 tracks; the last one is not used"
        );
        assert!(extra_titles_warning(Path::new("s"), 5, 1).ends_with("1 track; the last 4 are not used"));
    }
}
