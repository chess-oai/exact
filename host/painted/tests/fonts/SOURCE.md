# Color bitmap fixture

`NotoColorEmoji-subset.ttf` contains the arrows, dingbats, digit, keycap, flag and skin-tone sequences
in the font fallback tests, plus space, 😀, 🌈 and 🦀, from [Noto Color Emoji v2.047](https://github.com/googlefonts/noto-emoji/tree/v2.047).
Its CBDT/CBLC bitmap strikes exercise Swash's color bitmap placement.
Copyright 2022 Google Inc. The font is licensed under the SIL Open Font License 1.1; see
`NotoColorEmoji-LICENSE`.

Source: [NotoColorEmoji.ttf](https://raw.githubusercontent.com/googlefonts/noto-emoji/v2.047/fonts/NotoColorEmoji.ttf),
SHA-256 `39ee3c587e10e89669b9ff32703261d10d5f9c4dd5ad147b6b5a1c5200591817`.
Reproduce with fonttools 4.60.2:

```sh
pyftsubset NotoColorEmoji.ttf --unicodes=U+0020,U+0031,U+20E3,U+2194,U+2197,U+2615,U+270C,U+FE0F,U+1F1F8,U+1F1FA,U+1F308,U+1F3FD,U+1F44D,U+1F600,U+1F980 --output-file=NotoColorEmoji-subset.ttf
```

The tests use the DejaVu faces in `scripts/fixtures/fonts/assets` for Latin text;
their source and license are recorded beside them.

# Mixed presentation fixture

`MixedPresentation.ttf` is an original four-glyph test face. Glyph 1 is the
outline for ↗. Glyph 2 is ↔ with a blue COLR layer. Its text variation
(U+2194 U+FE0E) selects glyph 3 through a format 14 cmap.

`MixedPresentation-hand.ttf` uses the same family and upright style. Its only
Unicode mapping is U+270C to the uncoloured `up` outline from the first file.

# CJK outline fixture

`NotoSansCJKsc-subset.otf` contains exactly 中 (U+4E2D) and 日 (U+65E5),
the CJK characters in the mixed-script ink test. It is a subset of
[Noto Sans CJK SC 2.004](https://github.com/notofonts/noto-cjk/tree/Sans2.004).
Copyright 2014–2021 Adobe (http://www.adobe.com/), with Reserved Font Name
'Source'. The font is licensed under the SIL Open Font
License 1.1; see `NotoSansCJK-LICENSE`.

Source: [NotoSansCJKsc-Regular.otf](https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004/Sans/OTF/SimplifiedChinese/NotoSansCJKsc-Regular.otf),
SHA-256 `2c76254f6fc379fddfce0a7e84fb5385bb135d3e399294f6eeb6680d0365b74b`.
Reproduce with fonttools 4.67.0:

```sh
pyftsubset NotoSansCJKsc-Regular.otf --unicodes=U+4E2D,U+65E5 --output-file=NotoSansCJKsc-subset.otf
```

# Variable weight fixture

The declared-weight tests reuse `host/apple/tests/fonts/InterVariable.ttf`
in place, with its `Inter-LICENSE` beside it. Its `wght` axis spans 100–900
and defaults to 400.

# Variable width fixture

`RobotoFlex-subset.ttf` holds the glyphs of "Hamburgefonts EXACT" from Roboto
Flex, with every axis kept: `wght` 100–1000 and `wdth` 25–151 among them. The
declared-range tests draw it on both. Copyright 2017 The Roboto Flex Project
Authors (https://github.com/TypeNetwork/Roboto-Flex). The font is licensed
under the SIL Open Font License 1.1; see `RobotoFlex-LICENSE`.

Source: the copy at [SchroederNathan/react-native-motion@984e7c3](https://github.com/SchroederNathan/react-native-motion/blob/984e7c38884b95dae72e9c27259b7ef7d8287de8/apps/expo/components/animations/variable-font/assets/RobotoFlex.ttf),
SHA-256 `9b523f7d82593df0107173849ebb8c817471a1df4b4fb2c3cbf40cfd810c8281`.
Reproduce with fonttools 4.67.0:

```sh
pyftsubset RobotoFlex.ttf --text="Hamburgefonts EXACT" --layout-features='*' --output-file=RobotoFlex-subset.ttf
```

# Tall button fixture

`NotoNastaliqUrdu.ttf` is Noto Nastaliq Urdu 3.009. Its tall line and
joining strokes exercise button labels and metrics without a Latin glyph probe.
Copyright 2022 The Noto Project Authors; SIL Open Font License 1.1,
`NotoNastaliqUrdu-LICENSE`.

Source: [NotoNastaliqUrdu[wght].ttf](https://github.com/google/fonts/blob/900d04478c1245a3474c056d095eae15cdb3c8fd/ofl/notonastaliqurdu/NotoNastaliqUrdu%5Bwght%5D.ttf),
SHA-256 `98a4787f34eb6fde57fb9a1121a8f216301196ab0da98ea110cad581be8abbcd`.

# Monospace fixture

`JetBrainsMono-Regular.ttf` is JetBrains Mono 2.304 Regular, subset to Latin, Greek, punctuation,
arrows, math, box drawing and symbols with pyftsubset, keeping hinting, glyph names and OpenType
features. `installed_normal_monospace_is_used_for_normal_code` (`src/text.rs`) installs it as the
monospace face. Copyright 2020 The JetBrains Mono Project Authors; SIL Open Font License 1.1,
`JetBrainsMono-LICENSE`. SHA-256 `6d82ff020a21449727f96138b0138f5419803adfe4df7674d5be528e0b8e6662`.
