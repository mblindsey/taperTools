"""How the narrator says tapers' jargon.

The scripts are written the way they're read on screen (WAV, FLAC,
shntool); `speak()` rewrites a line the way a taper says it aloud before
it goes to the voice. The captions keep the written form.

Agreed with Michael: WAV is "wave", FLAC "flack", SHN alternates "shin"
and "shorten", APE is "ape", TTA and BWF are spelled out, with no pause
between the letters, shntool is "shin tool".

`python3 lexicon.py` prints how the voice will pronounce each entry (its
phonemes), to check a new one without listening.

Write abbreviations out in the scripts ("mister", "Saint", "versus"):
make_video.py's `sentences()` ends a caption after every "." followed by
a space, so "Mr." or "vs." would cut a caption short.
"""

import itertools
import re

LEX = [
    (r"\bWAVs\b", "waves"),
    (r"\bWAV\b", "wave"),
    (r"\bWave64\b", "wave sixty-four"),
    (r"\bpolywavs?\b", "poly-wave"),
    (r"\bFLACs\b", "flacks"),
    (r"\bFLAC\b", "flack"),
    (r"\bTaperBench\b", "Taper Bench"),
    (r"\bshntool\b", "shin tool"),
    (r"\bxACT\b", "ex-act"),
    # Initialisms are spelled with hyphens, never spaces: "T T A" makes
    # the voice pause between letters. Most need nothing: it spells
    # capitals it can't say as a word (TTA, BWF, LMA, PCM, DSD, FFP, AAC, CAF).
    (r"\bSBEs\b", "S-B-Es"),
    (r"\.ffp\b", "FFP"),
    (r"\.md5\b", "MD5"),
    (r"\.st5\b", "ST5"),
    (r"\.sfv\b", "SFV"),
    (r"\bkHz\b", "kilohertz"),
    (r"\bDAT\b", "dat"),
    (r"\bAPE\b", "ape"),
    (r"\bAU\b", "A-U"),
    (r"\bEQ\b", "E-Q"),
    (r"\bCLI\b", "C-L-I"),
    (r"\bAIFF\b", "A-I-F-F"),
    (r"\bNAS\b", "naz"),
    (r"\bLUFS\b", "luffs"),
    (r"\betree\b", "e-tree"),
]

def shn_cycle():
    """"SHN" said in turn as "shin" and "shorten". make_video.py starts a
    fresh one for each video, so how a script's SHNs are said depends only
    on that script, never on which videos were narrated before it."""
    return itertools.cycle(["shin", "shorten"])


def speak(text: str, shn=None) -> str:
    """The line as the narrator should say it. `shn` is the video's
    shn_cycle(); without one, the line starts its own."""
    shn = shn or shn_cycle()
    text = re.sub(r"\b([Aa])n (SHN)", r"\1 \2", text)
    text = re.sub(r"\bSHNs?\b", lambda m: "shins" if m.group(0).endswith("s") else next(shn), text)
    for pattern, said in LEX:
        text = re.sub(pattern, said, text)
    return text


if __name__ == "__main__":
    import sys
    from pathlib import Path

    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from make_video import kokoro

    k, _ = kokoro()
    words = [p.strip("\\b").replace("\\.", ".") for p, _ in LEX] + ["TTA", "BWF", "LMA", "PCM", "DSD", "AAC", "CAF", "SHN"]
    for w in words:
        line = f"Here is {w} again."
        print(f"{w:12} {k.tokenizer.phonemize(speak(line), 'en-gb')}")
