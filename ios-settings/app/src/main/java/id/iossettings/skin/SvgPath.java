package id.iossettings.skin;

import android.graphics.Path;

/** Parses the SVG path commands that the Material Symbols in {@link Icons} use: M L H V Q T Z. */
final class SvgPath {
    private final String s;
    private int i;

    private SvgPath(String s) { this.s = s; }

    static Path parse(String data) { return new SvgPath(data).run(); }

    private Path run() {
        Path p = new Path();
        float x = 0, y = 0, startX = 0, startY = 0, cx = 0, cy = 0;
        char cmd = 0, previous = 0;
        while (skip()) {
            if (Character.isLetter(s.charAt(i))) cmd = s.charAt(i++);
            boolean rel = Character.isLowerCase(cmd);
            float ox = rel ? x : 0, oy = rel ? y : 0;
            char c = Character.toUpperCase(cmd);
            switch (c) {
                case 'M':
                    x = ox + num(); y = oy + num();
                    startX = x; startY = y;
                    p.moveTo(x, y);
                    cmd = rel ? 'l' : 'L'; // further pairs are lines
                    break;
                case 'L': x = ox + num(); y = oy + num(); p.lineTo(x, y); break;
                case 'H': x = ox + num(); p.lineTo(x, y); break;
                case 'V': y = oy + num(); p.lineTo(x, y); break;
                case 'Q':
                    cx = ox + num(); cy = oy + num();
                    x = ox + num(); y = oy + num();
                    p.quadTo(cx, cy, x, y);
                    break;
                case 'T':
                    boolean smooth = previous == 'Q' || previous == 'T';
                    cx = smooth ? 2 * x - cx : x;
                    cy = smooth ? 2 * y - cy : y;
                    x = ox + num(); y = oy + num();
                    p.quadTo(cx, cy, x, y);
                    break;
                case 'Z': p.close(); x = startX; y = startY; break;
                default: throw new IllegalArgumentException("Unsupported path command " + cmd + " at " + i);
            }
            previous = c;
        }
        return p;
    }

    private boolean skip() {
        while (i < s.length() && (s.charAt(i) == ' ' || s.charAt(i) == ',')) i++;
        return i < s.length();
    }

    private float num() {
        skip();
        int start = i;
        boolean dot = false;
        while (i < s.length()) {
            char c = s.charAt(i);
            if (c == '-' && i != start || c == '.' && dot || c != '-' && c != '.' && !Character.isDigit(c)) break;
            dot |= c == '.';
            i++;
        }
        return Float.parseFloat(s.substring(start, i));
    }
}
