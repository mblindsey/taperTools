"""How the narrator says tapers' jargon.

The scripts are written the way they're read on screen (WAV, FLAC,
shntool); `speak()` rewrites a line the way a taper says it aloud before
it goes to the voice. The captions keep the written form.

Agreed with Michael: WAV is "wave", FLAC "flack", SHN alternates "shin"
and "shorten", APE is "ape", TTA and BWF are spelled out, shntool is
"shin tool".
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
    (r"\bLMA\b", "L M A"),
    (r"\bSBEs\b", "S B Ease"),
    (r"\bSBE\b", "S B E"),
    (r"\.ffp\b", "F F P"),
    (r"\.md5\b", "M D 5"),
    (r"\bkHz\b", "kilohertz"),
    (r"\bDAT\b", "dat"),
    (r"\bAPE\b", "ape"),
    (r"\bTTA\b", "T T A"),
    (r"\bBWF\b", "B W F"),
    (r"\bCAF\b", "C A F"),
    (r"\bAU\b", "A U"),
    (r"\bPCM\b", "P C M"),
    (r"\bDSD\b", "D S D"),
    (r"\bNAS\b", "naz"),
    (r"\bLUFS\b", "luffs"),
    (r"\betree\b", "e-tree"),
]

_shn = itertools.cycle(["shin", "shorten"])


def speak(text: str) -> str:
    """The line as the narrator should say it."""
    text = re.sub(r"\b([Aa])n (SHN)", r"\1 \2", text)
    text = re.sub(r"\bSHNs?\b", lambda m: "shins" if m.group(0).endswith("s") else next(_shn), text)
    for pattern, said in LEX:
        text = re.sub(pattern, said, text)
    return text
