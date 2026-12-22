# Make it real

![A cream page on an oak table, with a red ball, solid letters, a blue glass cube and a brass cone in front of it](cover.webp)

Three flat shapes are drawn on a page. The camera pulls back, the page turns out to
stand on a table, and the shapes drop out of it as solid things.

The [film](make-it-real.strok) is one Strøk file, and it plays to an eight-bar
[score](make-it-real.lace). The two are tied together by name: the score has the
sections `page`, `lift` and `room`, and the timeline uses those names as moments.

```strok
lift..room+1bar room.camera flat -> wide ease=in-out-cubic
drop-1beat..drop room.ball enter fall by=1.4 ease=out-bounce
```

## Render

Run these from the Lovelace repository root. The film needs FFmpeg, and a graphics
card that can trace rays.

```sh
cargo install --locked --root target/make-it-real --path strok/strok-cli
strok=target/make-it-real/bin/strok
film=examples/make-it-real/make-it-real.strok
"$strok" -f "$film" animate --fps 12 --width 640 --quality 0.05 --out draft.mp4
"$strok" -f "$film" animate --width 1280 --quality 0.25 --out make-it-real.mp4
```

One picture shows the light and the materials at their best:

```sh
"$strok" -f "$film" render --at 13s --width 1920 --out room.png
```

## Try a change

- Move the whole film into another place: replace `light window` with
  `light "place.hdr"`, a 360° photo, and add `backdrop sky`.
- Give the cube another `material`. `marble`, `wax` and `chrome` react to the light in
  very different ways.
- Give the sections of the score other lengths. The camera and the falling shapes
  follow.
