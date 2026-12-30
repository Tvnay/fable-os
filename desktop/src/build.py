#!/usr/bin/env python3
"""Regenerates the theme, colour scheme and wallpaper SVG. Only needed when changing the design."""
import math, pathlib
R = pathlib.Path(__file__).resolve().parent.parent

def frame(r, fill, opacity, margin, edge=.28):
    """A 9-slice Plasma frame: rounded slab, bright rim."""
    s, m = r, 40
    a, b, c = 0, s, s + m
    d = f'fill="{fill}" fill-opacity="{opacity}"'
    rim = f'fill="#fff" fill-opacity="{edge}"'
    i = s - 1   # the rim is filled, not stroked: Qt pads a stroke's bounds, which opens gaps at the corners
    arc = {  # corner path, rim path
        'topleft': (f'M0 {s}A{s} {s} 0 0 1 {s} 0V{s}Z', f'M0 {s}A{s} {s} 0 0 1 {s} 0V1A{i} {i} 0 0 0 1 {s}Z'),
        'topright': (f'M{c} 0A{s} {s} 0 0 1 {c+s} {s}H{c}Z', f'M{c} 0A{s} {s} 0 0 1 {c+s} {s}H{c+i}A{i} {i} 0 0 0 {c} 1Z'),
        'bottomleft': (f'M0 {c}A{s} {s} 0 0 0 {s} {c+s}V{c}Z', f'M0 {c}A{s} {s} 0 0 0 {s} {c+s}V{c+i}A{i} {i} 0 0 1 1 {c}Z'),
        'bottomright': (f'M{c} {c+s}A{s} {s} 0 0 0 {c+s} {c}H{c}Z', f'M{c} {c+s}A{s} {s} 0 0 0 {c+s} {c}H{c+i}A{i} {i} 0 0 1 {c} {c+i}Z')}
    side = {'top': (b, 0, m, s, f'M{b} 0H{c}V1H{b}Z'), 'bottom': (b, c, m, s, f'M{b} {c+i}H{c}V{c+s}H{b}Z'),
            'left': (0, b, s, m, f'M0 {b}H1V{c}H0Z'), 'right': (c, b, s, m, f'M{c+i} {b}H{c+s}V{c}H{c+i}Z')}
    o = []
    for p, dd, ri in (('', d, rim), ('mask-', 'fill="#000"', None)):
        o.append(f'<rect id="{p}center" x="{b}" y="{b}" width="{m}" height="{m}" {dd}/>')
        for k, (f, l) in arc.items():
            o.append(f'<g id="{p}{k}"><path d="{f}" {dd}/>' + (f'<path d="{l}" {ri}/>' if ri else '') + '</g>')
        for k, (x, y, w, h, l) in side.items():
            o.append(f'<g id="{p}{k}"><rect x="{x}" y="{y}" width="{w}" height="{h}" {dd}/>' + (f'<path d="{l}" {ri}/>' if ri else '') + '</g>')
    for i, k in enumerate(('top', 'bottom', 'left', 'right')):
        o.append(f'<rect id="hint-{k}-margin" x="{200+i*20}" y="0" width="{margin}" height="{margin}" fill="#f0f"/>')
    o.append('<rect id="hint-stretch-borders" x="290" y="0" width="4" height="4" fill="#f0f"/>')
    t = c + s
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{t+200}" height="{t}" viewBox="0 0 {t+200} {t}">' + ''.join(o) + '</svg>\n'

T = R / 'theme/FableOS'
for v, op in (('', .78), ('translucent/', .62), ('solid/', .96)):
    (T / f'{v}dialogs/background.svg').write_text(frame(18, '#1d1e23', op, 8))
    (T / f'{v}widgets/tooltip.svg').write_text(frame(10, '#1d1e23', op, 6))
    (T / f'{v}widgets/background.svg').write_text(frame(18, '#1d1e23', op, 10))
    (T / f'{v}widgets/panel-background.svg').write_text(frame(4, '#1d1e23', .9 if v == 'solid/' else .34, 2, 0))

def rgb(h): return ','.join(str(int(h[i:i+2], 16)) for i in (0, 2, 4))
base = dict(DecorationFocus='0a84ff', DecorationHover='4aa3ff', ForegroundActive='5cb0ff', ForegroundInactive='a5a8b0', ForegroundLink='5cb0ff',
            ForegroundNegative='ff6b61', ForegroundNeutral='ffb340', ForegroundNormal='f5f5f7', ForegroundPositive='3ddc68', ForegroundVisited='c792f0')
bg = dict(Button=('3a3b41', '45464d'), Complementary=('1d1e23', '26272d'), Header=('2a2b30', '232429'), Selection=('0a6be0', '0958b8'),
          Tooltip=('2a2b30', '323339'), View=('1b1c20', '212226'), Window=('232429', '2a2b30'))
out = []
for k, (n, alt) in bg.items():
    f = dict(base, BackgroundNormal=n, BackgroundAlternate=alt)
    if k == 'Selection': f.update(ForegroundActive='ffffff', ForegroundInactive='dbe9ff', ForegroundLink='ffffff')
    out.append(f'[Colors:{k}]\n' + ''.join(f'{a}={rgb(b)}\n' for a, b in sorted(f.items())))
out.append('[General]\nColorScheme=FableOS\nName=Fable OS\nshadeSortColumn=true\n\n[KDE]\ncontrast=4\n')
out.append(f"[WM]\nactiveBackground={rgb('2a2b30')}\nactiveBlend={rgb('f5f5f7')}\nactiveForeground={rgb('f5f5f7')}\ninactiveBackground={rgb('232429')}\ninactiveBlend={rgb('a5a8b0')}\ninactiveForeground={rgb('a5a8b0')}\n")
(R / 'color-schemes/FableOS.colors').write_text('\n'.join(out))

# Wallpaper: overlapping satin folds, each with a lit edge and a soft shadow.
folds = [('M-50 -50H1010C1110 120 960 420 640 690 330 950 90 1180 -50 1500Z', '#c08d48', '#ecd9b4', '#7d5330'),
         ('M930 -50H1850C2050 160 1800 420 1320 610 760 830 260 1080 20 1500H-60C90 1180 330 950 640 690 960 420 1110 120 930 -50Z', '#f1e5d8', '#6a4c3b', '#8f6a4f'),
         ('M2620 250C2180 520 1640 760 1240 1010 1010 1150 850 1310 780 1500H-20C260 1080 760 830 1320 610 1800 420 2050 160 1870 -50H2620Z', '#6f5a51', '#efe4da', '#a08c82'),
         ('M2620 250C2180 520 1640 760 1240 1010 1010 1150 850 1310 780 1500H1700C1800 1130 2180 760 2620 420Z', '#a99ba0', '#4a4462', '#8390aa'),
         ('M2620 420C2180 760 1800 1130 1700 1500H2620Z', '#6d7f8c', '#4e6272', '#d9dad8')]
edges = ['M960 -50C1110 120 960 420 640 690 330 950 90 1180 -30 1500', 'M1850 -50C2050 160 1800 420 1320 610 760 830 260 1080 20 1500',
         'M2620 250C2180 520 1640 760 1240 1010 1010 1150 850 1310 780 1500', 'M2620 420C2180 760 1800 1130 1700 1500']
g = ''.join(f'<linearGradient id="g{i}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{a}"/><stop offset=".5" stop-color="{b}"/><stop offset="1" stop-color="{c}"/></linearGradient>' for i, (_, a, b, c) in enumerate(folds))
s = ''.join(f'<path d="{f[0]}" fill="url(#g{i})"/>' for i, f in enumerate(folds))
s += ''.join(f'<g fill="none"><path d="{e}" stroke="#2a1c18" stroke-opacity=".45" stroke-width="70" filter="url(#b)" transform="translate(34 20)"/><path d="{e}" stroke="#fff6ea" stroke-opacity=".5" stroke-width="46" filter="url(#b)" transform="translate(-22 -10)"/><path d="{e}" stroke="#cdbfae" stroke-width="13"/><path d="{e}" stroke="#fffaf2" stroke-width="6" transform="translate(-2 -1)"/></g>' for e in edges)
(R / 'src/wallpaper.svg').write_text(f'<svg xmlns="http://www.w3.org/2000/svg" width="2560" height="1440" viewBox="0 0 2560 1440"><defs>{g}<filter id="b" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="34"/></filter></defs>{s}</svg>\n')

# Icon theme: system apps as glossy rounded tiles. Anything not listed falls back to Breeze or the app's own icon.
def tile(top, bottom, glyph):
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><defs>'
            f'<linearGradient id="a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient>'
            '<linearGradient id="h" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".6"/><stop offset=".5" stop-color="#fff" stop-opacity=".08"/><stop offset="1" stop-color="#fff" stop-opacity=".22"/></linearGradient></defs>'
            '<rect x="3" y="3" width="58" height="58" rx="14.5" fill="url(#a)"/><rect x="3.6" y="3.6" width="56.8" height="56.8" rx="13.9" fill="none" stroke="url(#h)" stroke-width="1.2"/>'
            f'{glyph}</svg>\n')
W, L = 'fill="#fff"', 'fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round" stroke-width='
gear = ''.join(f'<rect x="29" y="12.5" width="6" height="10" rx="2" {W} transform="rotate({a} 32 32)"/>' for a in range(0, 360, 45))
rays = [(0, 27), (31, 24), (62, 27), (92, 25), (121, 27), (150, 23), (181, 27), (211, 25), (241, 27), (271, 24), (302, 27), (331, 25)]
star = ''.join(f'<path d="M-2.1 0L-2.7 {-r+2.4}A2.7 2.4 0 0 1 2.7 {-r+2.4}L2.1 0Z" transform="translate(32 32) rotate({a})"/>' for a, r in rays)
bin_ = '<path d="M14 17H50L46.6 53A5 5 0 0 1 41.6 57.5H22.4A5 5 0 0 1 17.4 53Z" fill="#e9edf3" fill-opacity=".5" stroke="#fff" stroke-opacity=".85" stroke-width="1.4"/><path d="M23 24L25 50M32 24V50M41 24L39 50" stroke="#fff" stroke-opacity=".75" stroke-width="2" stroke-linecap="round"/><ellipse cx="32" cy="17" rx="19" ry="4.6" fill="#f7f9fc" fill-opacity=".85" stroke="#fff"/>'
paper = '<path d="M21 15L30 7 37 13 45 9 46 17H19Z" fill="#fff" stroke="#c9ced8"/>'
plain = lambda body: f'<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">{body}</svg>\n'
apps = {
    'org.kde.dolphin system-file-manager': tile('#5cc4ff', '#0a6fe8', f'<path d="M13 22A4 4 0 0 1 17 18H26L30 22.5H47A4 4 0 0 1 51 26.5V44A4 4 0 0 1 47 48H17A4 4 0 0 1 13 44Z" {W} fill-opacity=".6"/><rect x="13" y="27" width="38" height="21" rx="4" {W}/>'),
    'preferences-system systemsettings': tile('#a9aeb8', '#565b66', gear + f'<circle cx="32" cy="32" r="13.5" {W}/><circle cx="32" cy="32" r="6" fill="#6f747f"/>'),
    'utilities-terminal org.kde.konsole': tile('#43464f', '#101115', f'<path d="M17 23L26 32 17 41M31 42H45" {L}"4.2"/>'),
    'utilities-system-monitor org.kde.plasma-systemmonitor': tile('#2c3038', '#0f1116', '<path d="M11 35H20L25 21 33 46 39 29 42 35H53" fill="none" stroke="#4be37d" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round"/>'),
    'spectacle org.kde.spectacle': tile('#8d7bff', '#4a35d6', f'<path d="M15 24V19A4 4 0 0 1 19 15H24M40 15H45A4 4 0 0 1 49 19V24M49 40V45A4 4 0 0 1 45 49H40M24 49H19A4 4 0 0 1 15 45V40" {L}"3.6"/><circle cx="32" cy="32" r="8" {W}/>'),
    'kate org.kde.kate': tile('#3ad0c4', '#0b7f93', f'<path d="M25 21L14 32 25 43M39 21L50 32 39 43" {L}"4.2"/>'),
    'kwrite org.kde.kwrite': tile('#ffd85c', '#f5a50a', f'<rect x="16" y="13" width="32" height="38" rx="4" {W}/><path d="M22 23H42M22 31H42M22 39H34" stroke="#d99a16" stroke-width="2.8" stroke-linecap="round"/>'),
    'ark org.kde.ark': tile('#ffb25a', '#e06a12', f'<rect x="14" y="17" width="36" height="10" rx="3" {W}/><path d="M16.5 29.5H47.5V44A4 4 0 0 1 43.5 48H20.5A4 4 0 0 1 16.5 44Z" {W}/><rect x="26" y="33.5" width="12" height="4" rx="2" fill="#e27a22"/>'),
    'gwenview org.kde.gwenview': tile('#ff8fb0', '#e0447a', f'<rect x="13" y="16" width="38" height="32" rx="5" {W}/><circle cx="23" cy="25.5" r="3.6" fill="#ffb340"/><path d="M16 45L27 32 34 40 40 34 48 43V45Z" fill="#e45a89"/>'),
    'accessories-calculator org.kde.kcalc': tile('#5a5e68', '#24262c', f'<rect x="16" y="13" width="32" height="10" rx="3" {W}/>' + ''.join(f'<circle cx="{20+12*i}" cy="{31+8.5*j}" r="3.4" fill="{"#ff9f0a" if i == 2 else "#fff"}"/>' for i in range(3) for j in range(3))),
    'hwinfo': tile('#6db7ff', '#2a62d8', f'<circle cx="32" cy="20" r="3.6" {W}/><path d="M27 29H33V45M26 45.5H40" {L}"4.4"/>'),
    'partitionmanager': tile('#9aa3b2', '#4b5464', f'<rect x="13" y="20" width="38" height="24" rx="5" {W}/><path d="M19 32H33" stroke="#4b8df0" stroke-width="5" stroke-linecap="round"/><circle cx="44" cy="32" r="2.8" fill="#3ecf6b"/>'),
    'filelight': tile('#ff7d6b', '#c42d5a', f'<circle cx="32" cy="32" r="14.5" {L}"6" stroke-dasharray="52 12 14 13"/><circle cx="32" cy="32" r="5.5" {W}/>'),
    'haruna': tile('#ff6a88', '#b3204f', f'<path d="M25 20.5V43.5A1.6 1.6 0 0 0 27.4 44.9L46 33.4A1.6 1.6 0 0 0 46 30.6L27.4 19.1A1.6 1.6 0 0 0 25 20.5Z" {W}/>'),
    'kdeconnect': tile('#57d98a', '#109652', f'<rect x="22" y="12" width="20" height="40" rx="5" {W}/><rect x="25" y="17" width="14" height="25" rx="1.5" fill="#1fa962"/><circle cx="32" cy="47" r="2" fill="#1fa962"/>'),
    'kwalletmanager': tile('#8c6b52', '#4a3222', f'<rect x="13" y="20" width="38" height="27" rx="5" {W}/><path d="M51 28.5H41A5 5 0 0 0 41 38.5H51Z" fill="#8c6b52"/><circle cx="42" cy="33.5" r="2" {W}/>'),
    'preferences-desktop-emoticons': tile('#ffe066', '#ffb300', '<circle cx="24" cy="26" r="3.6" fill="#5a3b00"/><circle cx="40" cy="26" r="3.6" fill="#5a3b00"/><path d="M19 36A13.5 13.5 0 0 0 45 36Z" fill="#5a3b00"/>'),
    'org.pulseaudio.pavucontrol multimedia-volume-control': tile('#ff9d73', '#e8502e', f'<path d="M15 27H22L32 18.5V45.5L22 37H15Z" {W} stroke="#fff" stroke-width="2" stroke-linejoin="round"/><path d="M39 25.5A9 9 0 0 1 39 38.5M44.5 20A17 17 0 0 1 44.5 44" {L}"3.6"/>'),
    'fable-apps': tile('#e9edf5', '#aeb7c8', ''.join(f'<rect x="{14+13*i}" y="{14+13*j}" width="10" height="10" rx="3" fill="{c}"/>' for (i, j), c in zip([(i, j) for j in range(3) for i in range(3)], ['#ff5f57', '#ffb02e', '#34c759', '#0a84ff', '#8d5cf6', '#ff5c9a', '#32c7d9', '#5a6172', '#ff8a3c']))),
    'discord': tile('#7d88ff', '#4a55e0', f'<path d="M20 20Q32 15.5 44 20Q50.5 30 50 43Q45 47.5 40 48.5L37.6 44.5H26.4L24 48.5Q19 47.5 14 43Q13.5 30 20 20Z" {W}/><ellipse cx="25.8" cy="34" rx="3.7" ry="4.3" fill="#5a65ee"/><ellipse cx="38.2" cy="34" rx="3.7" ry="4.3" fill="#5a65ee"/>'),
    'vlc': tile('#ffffff', '#dfe4ec', '<path d="M29 13H35L45 45H19Z" fill="#ff8a00"/><path d="M26.2 22H37.8L40 29H24ZM22 36H42L44 42.500H20Z" fill="#fff"/><path d="M15 45H49L51.500 51H12.500Z" fill="#f07400"/>'),
    'mpv': tile('#8a5bd6', '#3d1f78', f'<circle cx="32" cy="32" r="16" {W} fill-opacity=".25"/><circle cx="32" cy="32" r="12" {W}/><path d="M28.500 26V38L39 32Z" fill="#5a2fa6"/>'),
    'kmenuedit': tile('#7fd1ff', '#2b83d6', f'<path d="M16 21H48M16 32H48M16 43H34" {L}"4.4"/>'),
    'btop': tile('#2f3440', '#0e1016', ''.join(f'<rect x="{14+8*i}" y="{50-h}" width="5.500" height="{h}" rx="1.500" fill="{c}"/>' for i, (h, c) in enumerate([(12, '#4be37d'), (22, '#4be37d'), (30, '#ffd34d'), (18, '#4be37d'), (34, '#ff6b61')]))),
    'gvim micro': tile('#5fd08a', '#1c7a45', f'<path d="M18 18L31 46 46 18" {L}"5"/>'),
    'user-trash': plain(bin_), 'user-trash-full': plain(paper + bin_),
    'claude-desktop': plain(f'<g fill="#1a1a1e" fill-opacity=".22" transform="translate(0 1.2)">{star}</g><g {W}>{star}</g>'),
}
I = R / 'icons/FableOS'
for d in ('apps', 'places', 'mimetypes'): (I / d).mkdir(parents=True, exist_ok=True)
for names, svg in apps.items():
    for n in names.split(): (I / ('places' if n.startswith('user-trash') else 'apps') / f'{n}.svg').write_text(svg)
# Folders and files. Every Breeze name gets drawn art, as a link to one of a few drawings.
def folder(top, bottom, glyph=''):
    return plain(f'<defs><linearGradient id="a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient></defs>'
        f'<path d="M5 17A6 6 0 0 1 11 11H23.500A5 5 0 0 1 27.300 12.800L30 16H53A6 6 0 0 1 59 22V30H5Z" fill="{bottom}"/><rect x="9" y="19" width="46" height="20" rx="3" fill="#fff" fill-opacity=".8"/>'
        f'<rect x="4" y="23" width="56" height="32" rx="6.500" fill="url(#a)"/><rect x="4.600" y="23.600" width="54.800" height="30.800" rx="5.900" fill="none" stroke="#fff" stroke-opacity=".5"/>{glyph}')
g_ = 'fill="none" stroke="#fff" stroke-opacity=".92" stroke-width="2.800" stroke-linecap="round" stroke-linejoin="round"'
w_ = 'fill="#fff" fill-opacity=".92"'
glyphs = {
    'documents text notes book log': f'<path d="M24 33H40M24 39H40M24 45H34" {g_}/>',
    'download downloads': f'<path d="M32 31V45M26 39.500L32 45.500 38 39.500" {g_}/>',
    'music sound podcast': f'<path d="M28 45V33L39 31V43" {g_}/><circle cx="25.500" cy="45" r="3" {w_}/><circle cx="36.500" cy="43" r="3" {w_}/>',
    'pictures picture images image drawing paint': f'<rect x="22" y="31" width="20" height="16" rx="3" {g_}/><path d="M24 45L30 38 34 42 37 40 41 45" {g_}/>',
    'video videos': f'<path d="M27.500 31.500V46.500L40.500 39Z" {w_}/>',
    'games': f'<rect x="20" y="33" width="24" height="13" rx="6.500" {g_}/><path d="M26 39.500H30M28 37.500V41.500M37 39.500H38" {g_}/>',
    'git development script html java build': f'<path d="M27 33L21 39 27 45M37 33L43 39 37 45" {g_}/>',
    'public publicshare network remote cloud': f'<circle cx="32" cy="39" r="8" {g_}/><path d="M24 39H40M32 31V47" {g_}/>',
    'locked encrypted': f'<rect x="25" y="37" width="14" height="10" rx="2" {w_}/><path d="M28 37V34.500A4 4 0 0 1 36 34.500V37" {g_}/>',
    'favorites important bookmark': f'<path d="M32 30.500L34.700 36 40.700 36.800 36.300 41 37.400 47 32 44.100 26.600 47 27.700 41 23.300 36.800 29.300 36Z" {w_}/>',
    'desktop': f'<rect x="21" y="31" width="22" height="13" rx="2.500" {g_}/><path d="M28 47.500H36" {g_}/>'}
hues = {'red': ('#ff8a80', '#d93a35'), 'orange': ('#ffbe6b', '#ee7d15'), 'yellow': ('#ffe071', '#f0b400'), 'green': ('#7be39a', '#23a455'), 'cyan': ('#7fe6ee', '#12a3b5'), 'violet': ('#b9a0ff', '#6f4be0'),
        'magenta': ('#ff9ad5', '#d43c94'), 'brown': ('#c9a183', '#84573a'), 'grey': ('#c3c9d3', '#7b8494'), 'black': ('#666c78', '#2a2e37')}
blue = ('#7ccbff', '#1f86f2')
def doc(color, glyph, page='#fff'):
    return plain(f'<path d="M12 9A6 6 0 0 1 18 3H38L52 17V55A6 6 0 0 1 46 61H18A6 6 0 0 1 12 55Z" fill="{page}"/><path d="M12 9A6 6 0 0 1 18 3H38L52 17V55A6 6 0 0 1 46 61H18A6 6 0 0 1 12 55Z" fill="none" stroke="#000" stroke-opacity=".14"/><path d="M38 3V12A5 5 0 0 0 43 17H52Z" fill="#cdd5e1"/><g fill="none" stroke="{color}" stroke-width="3.200" stroke-linecap="round" stroke-linejoin="round">{glyph}</g>')
lines = '<path d="M20 27H44M20 35H44M20 43H44M20 51H34"/>'
docs = {'text': doc('#9aa5b6', lines), 'code': doc('#2f7bf0', '<path d="M26 30L18 38.500 26 47M38 30L46 38.500 38 47"/>'), 'image': doc('#e4568c', '<rect x="19" y="26" width="26" height="22" rx="4"/><path d="M21 46L29 36 35 42 39 38 44 44"/>'),
        'audio': doc('#ff4f6d', '<path d="M27 48V31L41 28V45"/><circle cx="23.500" cy="48" r="3.500"/><circle cx="37.500" cy="45" r="3.500"/>'), 'video': doc('#7a55e8', '<path d="M26 28V48L43 38Z" fill="#7a55e8"/>'),
        'archive': doc('#e08a1e', '<path d="M32 22V26M32 30V34M32 38V42"/><rect x="27.500" y="45" width="9" height="8" rx="2"/>'), 'pdf': doc('#e3342f', '<path d="M20 50C28 46 33 36 32 28C31 24 28 26 29 30C31 38 38 45 45 44C48 43 46 40 42 41C34 42 26 45 20 50Z"/>'),
        'sheet': doc('#1f9d57', '<rect x="19" y="27" width="26" height="24" rx="2"/><path d="M19 35H45M19 43H45M28 27V51"/>'), 'slides': doc('#e8742a', '<rect x="18" y="28" width="28" height="18" rx="2.500"/><path d="M32 46V53"/>'),
        'program': tile('#6fa8ff', '#5a3fe0', f'<path d="M32 13L49 22V42L32 51 15 42V22Z" {W} fill-opacity=".28"/><path d="M32 13L49 22V42L32 51 15 42V22ZM15 22L32 31 49 22M32 31V51" {L}"2.800"/>')}
def kind(n):
    has = lambda *k: any(x in n for x in k)
    if has('appimage', 'executable', 'x-desktop', 'flatpak', 'x-msi', 'android-package'): return 'program'
    if n.startswith('image') or has('krita', 'gimp', 'photoshop', 'illustrator'): return 'image'
    if n.startswith('audio') or 'playlist' in n: return 'audio'
    if n.startswith('video'): return 'video'
    if 'pdf' in n or 'postscript' in n: return 'pdf'
    if has('spreadsheet', 'excel', 'csv', 'sheet'): return 'sheet'
    if has('presentation', 'powerpoint'): return 'slides'
    if has('zip', 'compress', 'tar', 'archive', 'rar', '7z', 'gzip', 'xz', 'zst', 'deb', 'rpm', 'iso', 'cd-image', 'jar', 'package'): return 'archive'
    if has('script', 'json', 'xml', 'html', 'css', 'python', 'java', 'x-c', 'x-h', 'php', 'ruby', 'rust', 'x-go', 'perl', 'sql', 'yaml', 'makefile', 'cmake', 'patch', 'typescript', 'qml', 'shell', 'text-x-'): return 'code'
    return 'text'
def link(path, target):
    path.unlink(missing_ok=True)
    path.symlink_to(target)
breeze = pathlib.Path('/usr/share/icons/breeze-dark')
names = lambda d: {f.stem for f in (breeze / d / '64').glob('*.svg')}
P, M = I / 'places', I / 'mimetypes'
(P / 'folder.svg').write_text(folder(*blue))
done = {'folder'}
for k, g in glyphs.items():
    first, *rest = k.split()
    (P / f'folder-{first}.svg').write_text(folder(*blue, g)); done.add(f'folder-{first}')
    for n in rest: link(P / f'folder-{n}.svg', f'folder-{first}.svg'); done.add(f'folder-{n}')
for h, c in hues.items(): (P / f'folder-{h}.svg').write_text(folder(*c)); done.add(f'folder-{h}')
(P / 'user-home.svg').write_text(folder(*blue, f'<path d="M23 39.500L32 31.500 41 39.500M26 38.500V46.500H38V38.500" {g_}/>'))
for n, t in {'user-desktop': 'desktop', 'desktop': 'desktop', 'library-music': 'music', 'favorites': 'favorites'}.items(): link(P / f'{n}.svg', f'folder-{t}.svg')
for n in names('places') | {'inode-directory'}:
    if n.startswith(('folder', 'inode')) and n not in done: link(P / f'{n}.svg', 'folder.svg')
for n, svg in docs.items(): (M / f'fable-{n}.svg').write_text(svg)
types = {t.strip().replace('/', '-') for t in open('/usr/share/mime/types') if t.startswith(('audio/', 'video/', 'image/', 'text/'))}
for f in M.glob('*-x-generic.svg'): f.unlink()
# No *-x-generic: KDE would also show it for audio-volume-high, text-field, image-missing...
for n in {n for n in names('mimetypes') | types | {'application-vnd.appimage', 'unknown'} if not n.endswith('-x-generic')}: link(M / f'{n}.svg', f'fable-{kind(n)}.svg')
size = 'Size=64\nMinSize=22\nMaxSize=1024\nType=Scalable\n'
(I / 'index.theme').write_text(f'[Icon Theme]\nName=Fable OS\nComment=Glossy tiles for apps, folders and files\nInherits=breeze-dark,breeze,hicolor\nDirectories=apps,places,mimetypes,breeze\n\n[apps]\nContext=Applications\n{size}\n[places]\nContext=Places\n{size}\n[mimetypes]\nContext=MimeTypes\n{size}\n[breeze]\n{size}')

# KDE shortens a missing name ("folder-new" -> "folder") before asking the parent theme, so list what must stay Breeze's; install.sh links those.
mine = {f.stem for f in I.rglob('*.svg')}
def shortened(n): return any(n.rsplit('-', i)[0] in mine for i in range(1, n.count('-') + 1))
keep = sorted(n for n in {f.stem for f in breeze.rglob('*.svg')} - mine if shortened(n))
(R / 'icons/breeze-names').write_text('\n'.join(keep) + '\n')

# Apps whose icon is already finished art; AppIcon.qml puts every other app on a matching tile.
own = """fable fable-store fable-files echo-music systemsettings kdesystemsettings brave-browser com.anthropic.Claude claude-desktop discord vlc mpv btop vim gvim micro org.kde.dolphin org.kde.konsole org.kde.kate org.kde.kwrite org.kde.ark org.kde.gwenview
org.kde.kcalc org.kde.kinfocenter org.kde.partitionmanager org.kde.filelight org.kde.haruna org.kde.kdeconnect.app org.kde.kdeconnect.nonplasma org.kde.kdeconnect.sms org.kde.kwalletmanager org.kde.kmenuedit
org.kde.plasma.emojier org.kde.plasma-systemmonitor org.kde.spectacle org.pulseaudio.pavucontrol""".split()
(R / 'common/icons.js').write_text('.pragma library\nconst own = new Set(' + repr(own) + ')\n')
