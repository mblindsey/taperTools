# Print case inserts {#print-case-inserts}

*Video: [T13. Print case inserts](videos.md#t13-inserts)*

**Tools › Print case inserts** makes inserts for the cases of the discs
and tapes you trade or keep: the front insert and tray card of a CD
jewel case, the wrap of a DVD case, and J-cards for cassettes and DATs.
Each has the band, the date, the venue and the setlist, with a picture
or two. They are saved as a PDF laid out on plain Letter or A4 paper, to
print at home and cut out.

![Tools › Print case inserts: a CD front insert and tray card for a two-disc show, with a show photo on the front](images/tools-inserts.png)

The same from the command line, from a show's info file:

```sh
taper insert show.txt --picture art.jpg                 # CD front insert and tray card
taper insert show.txt -k dvd,cassette,dat --paper a4 \
    --picture front.jpg --picture2 crowd.jpg -o inserts.pdf
```

## What to print {#what-to-print}

| Insert | Size (mm) | What's on it |
| --- | --- | --- |
| CD front insert | 120 × 120 | The front picture, with the band, date and venue under it (larger and alone with no picture) |
| CD tray card | 151 × 118 | The band and show, the setlist with track lengths, the second picture and the source, lineage and taper; a spine at each side |
| DVD case wrap | 273 × 183 | Back (like the tray card), a 14 mm spine and the front (like the CD front), for a standard DVD case |
| Cassette J-card | 101.6 × 101.6 | Front (65 mm: picture, band, date, venue, setlist), spine (12.7 mm) and flap (23.9 mm: credits and the second picture) |
| DAT J-card | 75 × 98 | Front (55 mm), spine (13 mm) and flap (30 mm), as the cassette's |

Tick the ones you want. The CD front insert and tray card share a page;
the DVD wrap gets a page of its own, turned sideways; the cassette and
DAT J-cards share one. DVD cases are handy for audio CDs and data discs
too: a two-disc DVD case holds a long show.

## Details and setlist {#details}

**Details and setlist from** chooses where everything comes from:

- **Show info**: the band, date, venue and city from the
  [Show info](show-info.md) tab. When the show is split in the
  [Editor](editor.md), the setlist is its tracks, with their lengths,
  sets and disc breaks (numbered from 1 on each disc, as a CD player
  shows them). Before that, it's the songs in Show info's setlist.
- **An info file**: the info file of a show you finished earlier. Its
  first lines are the band, date, venue and city (as TaperBench and most
  tapers write them); its numbered track lines, with the disc and set
  headings among them, are the setlist; its `Source:`, `Lineage:` and
  `Taper:` lines go on the backs.

A song that goes into the next keeps its `>`. A setlist too long for its
panel is set smaller, and spread over up to three columns, until it
fits; one too long even for the smallest size ends with "…": shorten a
few titles, or print a DVD wrap, which has the most room.

Text is printed in Helvetica. Letters it lacks are printed without their
accents (ő as o), and other scripts as `?`.

## Pictures {#pictures}

- **Front picture** goes on the fronts: the CD front insert, the DVD
  front and the J-cards. It is Show info's
  [cover](show-info.md#album-art) unless you choose another, such as
  another photo you took at the show. It fills its space, trimmed evenly at the
  sides or top and bottom to fit.
- **Second picture** goes on the backs, whole: beside the setlist on the
  CD tray card and the DVD's back, and on a J-card's flap.

JPEG, PNG and GIF pictures can be used (and Show info's cover can also
be a HEIC photo straight from an iPhone). A phone photo is turned upright
as the phone took it. Pictures larger than 2000 pixels are made smaller
in the PDF, which is still about 400 dpi on the largest insert.

## Printing {#printing}

1. Choose the **Paper** you print on: Letter (8.5 × 11 in) or A4. The
   inserts are the same size on either.
2. Click **Save PDF…**, then **Open PDF** to print it from your PDF
   viewer.
3. Print at **100 %** or **Actual size**. "Fit to page" or "Shrink to
   fit" makes the inserts too small for their cases.
4. Cut on the thin solid lines (the crop marks outside the corners help
   with a paper trimmer), and fold on the dashed lines.

The DVD wrap is 273 mm wide, so on Letter paper it comes within about
3 mm of the page's sides, where some printers can't print: the edge of
the picture may be cut a little. A4 leaves 12 mm.

Cases vary by a millimetre or two between makers. If an insert is a
little tight, trim a hair off its edge; a fold can move a little too.
Heavier paper (matte photo paper or card stock, about 160 g/m² or
60 lb cover) holds a fold better than copy paper.
