#!/usr/bin/env python3
"""Draws the icons of Fable's own apps. The trident is the same one everywhere."""
import math, pathlib, re
root = pathlib.Path(__file__).parents[2]
inner = re.search(r'<path d="M300 82.*(?=</g>)', (root / 'store/ui/trident.svg').read_text(), re.S)[0].replace('\n', '')

def trident(x, y, height, fill, more=''):
    s = height / 436
    return f'<g fill="{fill}" {more} transform="translate({x} {y}) scale({s:.4f}) translate(-300 -300)">{inner}</g>'
def tile(top, low, body, defs=''):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><defs><linearGradient id="a" x2="0" y2="1"><stop stop-color="{top}"/><stop offset="1" stop-color="{low}"/></linearGradient><linearGradient id="h" x2="0" y2="1"><stop stop-color="#fff" stop-opacity=".6"/><stop offset=".5" stop-color="#fff" stop-opacity=".08"/><stop offset="1" stop-color="#fff" stop-opacity=".22"/></linearGradient><linearGradient id="g" x2="0" y2="1"><stop stop-color="#fff2b8"/><stop offset=".5" stop-color="#f3c64f"/><stop offset="1" stop-color="#c98a1c"/></linearGradient>{defs}</defs><rect x="3" y="3" width="58" height="58" rx="14.5" fill="url(#a)"/><rect x="3.6" y="3.6" width="56.8" height="56.8" rx="13.9" fill="none" stroke="url(#h)" stroke-width="1.2"/>{body}</svg>\n'''

teeth = ''.join(f'<rect x="28.6" y="9.5" width="6.8" height="11" rx="2.2" transform="rotate({a} 32 32)"/>' for a in range(0, 360, 45))
lines = lambda y, n, x2: ''.join(f'<path d="M19 {y + 6 * i}H{x2}"/>' for i in range(n))
icons = {
    'files/ui/files.svg': tile('#5cc4ff', '#0a5fdc',
        '<path d="M12 21a4 4 0 0 1 4-4h9.500l4.500 5H48a4 4 0 0 1 4 4V44H12Z" fill="#cfe9ff"/><rect x="12" y="25.500" width="40" height="23.500" rx="4.500" fill="#fff"/>' + trident(32, 37.2, 18.5, '#0f63de')),
    'settings/ui/settings.svg': tile('#a9aeb8', '#4c515c',
        f'<g fill="#fff">{teeth}<circle cx="32" cy="32" r="17"/></g>' + trident(32, 32, 24, '#4c515c')),
    'store/ui/store.svg': tile('#3fb6ff', '#2a4fd8',
        '<path d="M23 25V20A9 9 0 0 1 41 20V25" fill="none" stroke="#fff" stroke-width="3.2" stroke-linecap="round"/><path d="M15.500 24H48.500L51 48A5 5 0 0 1 46 53H18A5 5 0 0 1 13 48Z" fill="#fff"/>' + trident(32, 39, 23, '#2a4fd8')),
    'notes/ui/notes.svg': tile('#ffd766', '#f0a417',
        '<path d="M14 18a4 4 0 0 1 4-4H46a4 4 0 0 1 4 4V46a4 4 0 0 1-4 4H18a4 4 0 0 1-4-4Z" fill="#fff"/><g stroke="#c9b27a" stroke-width="2" stroke-linecap="round">'
        + lines(23, 4, 29) + '</g>' + trident(39.5, 32, 26, '#d98a0c')),
    'notes/ui/stickies.svg': tile('#7a6cf0', '#4334b4',
        '<rect x="17" y="12" width="33" height="33" rx="4" fill="#ffb9cd" transform="rotate(7 33 28)"/><path d="M14 20a4 4 0 0 1 4-4H43a4 4 0 0 1 4 4V41L37 51H18a4 4 0 0 1-4-4Z" fill="#ffe27a"/><path d="M47 41H40a3 3 0 0 0-3 3V51Z" fill="#e2b53a"/>'
        + trident(29, 32.5, 24, '#8a5f0a')),
    'desktop/icons/FableOS/apps/org.kde.konsole.svg': tile('#2b2a2c', '#060607',
        trident(22, 32, 27, 'url(#t)') + '<path d="M36 42H49" stroke="#ffe08a" stroke-width="4" stroke-linecap="round"/>',
        '<linearGradient id="t" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1="82" y2="518"><stop stop-color="#fff6cf"/><stop offset=".5" stop-color="#f3c64f"/><stop offset="1" stop-color="#c98a1c"/></linearGradient>'),
}
plus = lambda x, y, d: f'<path d="M{x-4} {y}H{x+4}{d}"/>'
icons |= {
    'apps/ui/calc.svg': tile('#565a66', '#23252c',
        '<rect x="15" y="11" width="34" height="42" rx="6" fill="#fff"/><rect x="19" y="15" width="26" height="13" rx="3" fill="#ffb63d"/>' + trident(39, 21.5, 10, '#7a4a00')
        + '<g stroke="#4a4e59" stroke-width="2.6" stroke-linecap="round">' + plus(24, 36, 'M24 32V40') + plus(40, 36, '') + '<path d="M21.500 43.500L26.500 48.500M26.500 43.500L21.500 48.500"/>' + plus(40, 44.5, '') + plus(40, 48.5, '') + '</g>'),
    'apps/ui/monitor.svg': tile('#38e0a4', '#0a7d66',
        '<rect x="11" y="14" width="42" height="30" rx="5" fill="#062b26"/><path d="M15 33H23L27 22L33 38L37 29H49" fill="none" stroke="#7dffd0" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>' + trident(32, 50.5, 9.500, '#fff')),
    'apps/ui/text.svg': tile('#6aa8ff', '#3056d6',
        '<path d="M17 14a4 4 0 0 1 4-4H37L48 21V50a4 4 0 0 1-4 4H21a4 4 0 0 1-4-4Z" fill="#fff"/><path d="M37 10L48 21H40a3 3 0 0 1-3-3Z" fill="#bcd4ff"/><g stroke="#9fb4da" stroke-width="2.2" stroke-linecap="round"><path d="M23 29H42M23 35H42M23 41H31M23 47H29"/></g>' + trident(39, 44.5, 13, '#3056d6')),
    'installer/ui/setup.svg': tile('#ffe08a', '#d9961f',
        '<path d="M14 40V46a6 6 0 0 0 6 6H44a6 6 0 0 0 6-6V40" fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round"/>' + trident(32, 28, 34, '#fff', '') ),
    'apps/ui/play.svg': tile('#b06cff', '#5a22c9',
        '<circle cx="32" cy="32" r="20.500" fill="#fff"/><path d="M26 21.500a1.600 1.600 0 0 1 2.400-1.400L44.500 30.600a1.600 1.600 0 0 1 0 2.800L28.400 43.900a1.600 1.600 0 0 1-2.400-1.400Z" fill="#6a2fd6"/>' + trident(32.2, 32, 11, '#fff')),
    'apps/ui/tour.svg': tile('#ffcf5c', '#e8772e',
        '<circle cx="32" cy="32" r="20" fill="#fff"/><g stroke="#e0b98a" stroke-width="2.4" stroke-linecap="round"><path d="M32 14.500V18M32 46V49.500M14.500 32H18M46 32H49.500"/></g>' + trident(32, 32, 25, '#d9651f')),
    'apps/ui/view.svg': tile('#ff9a7a', '#d8407c',
        '<rect x="11" y="15" width="42" height="34" rx="5" fill="#fff"/><path d="M14 43L25 30L33 39L38 34L50 45V44a2 2 0 0 1-2 2H16a2 2 0 0 1-2-2Z" fill="#2fae86"/>' + trident(41, 25, 13, '#ff9d1c')),
}
icons['terminal/trident.svg'] = icons['desktop/icons/FableOS/apps/org.kde.konsole.svg']
for name, text in icons.items():
    (root / name).write_text(text)
