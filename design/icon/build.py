"""Draws the chosen comet as still vector files: the app icon and the two
layers of the loading animation. Run it from the repository's root."""
from math import asin, atan2, cos, hypot, pi, sin

BLUE = '#0a5cff'
FACE = '<g fill="none" stroke="{c}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round" transform="translate({x} {y}) scale({s})"><path d="M-25-12-11 0-25 12"/><path d="M8 11H30"/></g>'


def outline(point, radius, n=160):
    """The edge of a disc that moves along `point` while it shrinks."""
    one, two = [], []
    d = 1e-3
    for i in range(n + 1):
        t = i / n
        (x, y), r = point(t), radius(t)
        a, b = point(max(0, t - d)), point(min(1, t + d))
        w = min(1, t + d) - max(0, t - d)
        vx, vy = (b[0] - a[0]) / w, (b[1] - a[1]) / w
        v = hypot(vx, vy)
        k = -(radius(min(1, t + d)) - radius(max(0, t - d))) / w / v
        at, off = atan2(vy, vx), pi / 2 - asin(max(-1, min(1, k)))
        one.append((x + r * cos(at + off), y + r * sin(at + off)))
        two.append((x + r * cos(at - off), y + r * sin(at - off)))
    return one, two, point(1), radius(1)


def path(point, radius):
    one, two, _, r = outline(point, radius)
    p = 'M' + 'L'.join(f'{x:.2f} {y:.2f}' for x, y in one)
    p += f'A{r:.2f} {r:.2f} 0 0 0 {two[-1][0]:.2f} {two[-1][1]:.2f}L'
    return p + 'L'.join(f'{x:.2f} {y:.2f}' for x, y in reversed(two)) + 'Z'


def comet(colour, face):
    # A tail that bends a little, so that it does not read as a map pin.
    x0, y0, r = 87, 113, 55
    point = lambda t: (x0 + 75 * t + 10 * sin(pi * t), y0 - 78 * t + 10 * sin(pi * t))
    radius = lambda t: 3.8 + (r - 3.8) * (1 - t) * (.6 + .4 * (1 - t))
    return (f'<circle cx="{x0}" cy="{y0}" r="{r}" fill="{colour}"/><path d="{path(point, radius)}" fill="{colour}"/>'
            + FACE.format(c=face, w=11.5, x=x0 - 3, y=y0 + 1, s=1.18))


def icon(ground, colour, face):
    back = f'<rect width="1024" height="1024" fill="{ground}"/>' if ground else ''
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">{back}'
            f'<g transform="translate(-8 -6) scale(5.2)">{comet(colour, face)}</g></svg>\n')


def loading():
    # The head goes round 50,50 clockwise, the tail follows on the same circle.
    way, head, back = 23, 18.5, 1.8
    point = lambda t: (50 + way * cos(-back * t), 50 + way * sin(-back * t))
    radius = lambda t: 1.4 + (head - 1.4) * (1 - t) * (.75 + .25 * (1 - t))
    # Discs instead of one outline: the inner edge crosses itself here.
    discs = ''.join(f'<circle cx="{x:.2f}" cy="{y:.2f}" r="{radius(i / 90):.2f}"/>' for i in range(91) for x, y in [point(i / 90)])
    body = f'<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100" fill="#000">{discs}</svg>\n'
    # Drawn on the head where it is at first, at the right.
    face = ('<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40" viewBox="0 0 40 40">'
            + FACE.format(c='#000', w=12.5, x=19, y=20.4, s=.38) + '</svg>\n')
    return body, face


out = {'assets/brand/icon.svg': icon(BLUE, '#fff', BLUE)}
out['assets/brand/comet-turn.svg'], out['assets/brand/comet-face.svg'] = loading()
for name, text in out.items():
    open(name, 'w').write(text)
    # The page beside this script shows the same, in its colours: the app
    # gives them its own.
    text = text.replace('fill="#000"', f'fill="{BLUE}"').replace('stroke="#000"', 'stroke="#fff"')
    open('design/icon/' + name.rsplit('/', 1)[1], 'w').write(text)
