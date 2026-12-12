# Fonts

| File | Source | License |
|---|---|---|
| `Inter-Regular.ttf`, `Inter-SemiBold.ttf` | [Inter 4.1](https://github.com/rsms/inter/releases/tag/v4.1), `extras/ttf` | SIL OFL 1.1 (`Inter-LICENSE.txt`) |
| `JetBrainsMono-Regular.ttf` | [JetBrains Mono 2.304](https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304), `fonts/ttf` | SIL OFL 1.1 (`JetBrainsMono-OFL.txt`) |

The files are subset to Latin (with Vietnamese), punctuation, currency and a
few symbols, without hinting (egui does not use it), to keep the binary small.
Characters outside the subset fall back to the platform fonts. To regenerate:

```sh
U="U+0020-007E,U+00A0-017F,U+0192,U+01A0-01B0,U+0218-021B,U+02C6-02DD,U+0300-0323,U+1EA0-1EF9,U+2000-206F,U+20A0-20CF,U+2100-215F,U+2190-2199,U+2212,U+2260-2265,U+FEFF,U+FFFD"
pyftsubset Inter-Regular.ttf  --unicodes="$U" --layout-features='kern,liga,calt,tnum,ccmp,locl,mark,mkmk' --no-hinting --desubroutinize --output-file=Inter-Regular.ttf
pyftsubset Inter-SemiBold.ttf --unicodes="$U" --layout-features='kern,liga,calt,tnum,ccmp,locl,mark,mkmk' --no-hinting --desubroutinize --output-file=Inter-SemiBold.ttf
pyftsubset JetBrainsMono-Regular.ttf --unicodes="$U,U+2500-257F" --layout-features='kern,ccmp,locl,mark,mkmk' --no-hinting --output-file=JetBrainsMono-Regular.ttf
```
