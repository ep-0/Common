//! From letters strewn over a page to its text in the order it is read.
//!
//! A PDF says only where each letter stands. Letters that follow each other are joined to pieces, pieces beside each
//! other to stretches of a line (across the gaps between words, not across the gap between two columns), stretches to
//! columns wherever an empty strip runs down between them, and within a column to lines. Type that runs another way
//! than most of the page (a note up the margin) comes after the rest.

use crate::glyphs::{Mark, Marks};
use crate::words::{CharBox, PageText};

/// The widest gap within a line, in heights of its type. Wider ones stand between columns.
const WIDEST_GAP: f32 = 0.9;
/// The narrowest gap that is a space between words.
const SPACE: f32 = 0.15;
/// A letter this much larger than its neighbours stands at the head of a chapter and reaches down several lines.
const INITIAL: f32 = 1.9;

/// A letter on an upright page.
#[derive(Clone, Copy, Debug)]
struct Letter {
    ch: char,
    x0: f32,
    x1: f32,
    base: f32,
    size: f32,
}

/// Letters that follow each other on one baseline.
#[derive(Clone, Debug)]
struct Piece {
    letters: Vec<Letter>,
    x0: f32,
    x1: f32,
    base: f32,
    size: f32,
}

/// Pieces beside each other: a line of one column, or a part of one.
#[derive(Clone, Debug)]
struct Stretch {
    pieces: Vec<Piece>,
    x0: f32,
    x1: f32,
    base: f32,
    size: f32,
    /// How many letters, without spaces.
    count: usize,
}

/// A character and its box on an upright page: left, top, right, bottom.
type Set = (char, [f32; 4]);

pub fn read(page: Marks) -> PageText {
    // The four ways type can run: across, down, upside down, up. Most of the page's letters come first.
    let mut ways: [Vec<Letter>; 4] = Default::default();
    for mark in &page.marks {
        let way = way(mark);
        ways[way].push(upright(mark, way));
    }
    let mut order = [0, 1, 2, 3];
    order.sort_by_key(|&way| std::cmp::Reverse(ways[way].len()));
    let mut out = PageText::default();
    for way in order {
        for line in lines(std::mem::take(&mut ways[way])) {
            if !out.text.is_empty() {
                out.text.push('\n');
            }
            for (ch, b) in line {
                let [x0, y0, x1, y1] = turned_back(b, way);
                let hold = |v: f32, most: f32| v.clamp(0.0, most.max(0.0));
                let (w, h) = page.size;
                out.chars.push(CharBox { at: out.text.len(), x0: hold(x0, w), y0: hold(y0, h), x1: hold(x1, w), y1: hold(y1, h) });
                out.text.push(ch);
            }
        }
    }
    out
}

/// Which way a letter runs: 0 across, 1 down, 2 upside down, 3 up.
fn way(mark: &Mark) -> usize {
    let (dx, dy) = (mark.to.0 - mark.from.0, mark.to.1 - mark.from.1);
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 { 0 } else { 2 }
    } else if dy > 0.0 {
        1
    } else {
        3
    }
}

/// The letter as if its way were across.
fn upright(mark: &Mark, way: usize) -> Letter {
    let turn = |(x, y): (f32, f32)| match way {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    };
    let (from, to) = (turn(mark.from), turn(mark.to));
    Letter { ch: mark.ch, x0: from.0, x1: to.0.max(from.0), base: from.1, size: mark.size }
}

fn turned_back([x0, y0, x1, y1]: [f32; 4], way: usize) -> [f32; 4] {
    match way {
        0 => [x0, y0, x1, y1],
        1 => [-y1, x0, -y0, x1],
        2 => [-x1, -y1, -x0, -y0],
        _ => [y0, -x1, y1, -x0],
    }
}

fn lines(letters: Vec<Letter>) -> Vec<Vec<Set>> {
    let stretches = stretches(pieces(accents(letters)));
    if stretches.is_empty() {
        return Vec::new();
    }
    let usual = usual_size(&stretches);
    let (body, mut beside, cut) = margins(stretches, usual);
    let mut rows = Vec::new();
    // Where numbers are to be cut off the lines, the page keeps to no edges until its lines show them (`columns`).
    columns(body, usual, 0, cut.then_some((None, None)), &mut rows, &mut beside);
    beside.sort_by(|a, b| a.base.total_cmp(&b.base));
    rows.extend(beside.into_iter().map(|s| s.pieces));
    rows.into_iter().map(set).filter(|line| !line.is_empty()).collect()
}

/// Puts accents that are drawn as signs of their own onto their letters: "´e" becomes "é".
fn accents(letters: Vec<Letter>) -> Vec<Letter> {
    let combining = |c: char| {
        Some(match c {
            '´' => '\u{301}',
            '`' => '\u{300}',
            '¨' => '\u{308}',
            'ˆ' => '\u{302}',
            '˜' => '\u{303}',
            '¯' => '\u{304}',
            '˘' => '\u{306}',
            '˙' => '\u{307}',
            '˚' => '\u{30A}',
            'ˇ' => '\u{30C}',
            '˝' => '\u{30B}',
            '¸' => '\u{327}',
            '˛' => '\u{328}',
            '\u{300}'..='\u{36F}' => c,
            _ => return None,
        })
    };
    let onto = |accent: &Letter, letter: &Letter| {
        let sign = combining(accent.ch)?;
        let middle = accent.x0.midpoint(accent.x1);
        let over = letter.x0 - 0.1 * letter.size <= middle && middle <= letter.x1 + 0.1 * letter.size;
        let plain = match letter.ch {
            'ı' => 'i',
            'ȷ' => 'j',
            c => c,
        };
        (over && (accent.base - letter.base).abs() < letter.size * 0.6)
            .then(|| unicode_normalization::char::compose(plain, sign))
            .flatten()
    };
    let mut out: Vec<Letter> = Vec::with_capacity(letters.len());
    let mut waiting: Option<Letter> = None;
    for mut letter in letters {
        if let Some(accent) = waiting.take() {
            match onto(&accent, &letter) {
                Some(whole) => letter.ch = whole,
                None => out.push(accent),
            }
        }
        if combining(letter.ch).is_some() {
            match out.last_mut().and_then(|last| Some((onto(&letter, last)?, last))) {
                Some((whole, last)) => last.ch = whole,
                None => waiting = Some(letter),
            }
        } else {
            out.push(letter);
        }
    }
    out.extend(waiting);
    out
}

/// Joins letters that were drawn one after the other and stand so.
fn pieces(letters: Vec<Letter>) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    for l in letters {
        let follows = pieces.last().is_some_and(|p| {
            let size = p.size.max(l.size);
            let gap = l.x0 - p.x1;
            (p.base - l.base).abs() <= 0.12 * size
                && p.size.min(l.size) >= 0.8 * size
                && gap >= -0.3 * size
                && gap <= WIDEST_GAP * size
        });
        match pieces.last_mut() {
            Some(p) if follows => {
                if l.ch != ' ' {
                    p.x1 = p.x1.max(l.x1);
                }
                p.letters.push(l);
            }
            // A space that begins a piece says nothing.
            _ if l.ch == ' ' => {}
            _ => pieces.push(Piece { x0: l.x0, x1: l.x1, base: l.base, size: l.size, letters: vec![l] }),
        }
    }
    pieces
}

/// Whether two pieces stand beside each other on a line, or one is a small raised or lowered sign at the other.
fn beside(a: &Piece, b: &Piece) -> bool {
    let (big, small) = if a.size >= b.size { (a, b) } else { (b, a) };
    let gap = a.x0.max(b.x0) - a.x1.min(b.x1);
    if big.size > INITIAL * small.size || gap < -0.3 * big.size || gap > WIDEST_GAP * big.size {
        return false;
    }
    let raised = big.base - small.base;
    raised.abs() <= 0.25 * big.size || (small.size < 0.85 * big.size && (-0.3 * big.size..=0.65 * big.size).contains(&raised))
}

/// Joins pieces that stand beside each other.
fn stretches(mut pieces: Vec<Piece>) -> Vec<Stretch> {
    pieces.sort_by(|a, b| a.base.total_cmp(&b.base));
    let largest = pieces.iter().fold(0.0_f32, |m, p| m.max(p.size)).min(60.0);
    let mut group: Vec<usize> = (0..pieces.len()).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    for i in 0..pieces.len() {
        for j in i + 1..pieces.len() {
            if pieces[j].base - pieces[i].base > 0.65 * largest {
                break;
            }
            if beside(&pieces[i], &pieces[j]) {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut together: Vec<Vec<Piece>> = vec![Vec::new(); pieces.len()];
    for (i, piece) in pieces.into_iter().enumerate() {
        let root = root(&mut group, i);
        together[root].push(piece);
    }
    together.into_iter().filter(|g| !g.is_empty()).map(stretch).collect()
}

fn stretch(mut pieces: Vec<Piece>) -> Stretch {
    pieces.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let letters = |p: &Piece| p.letters.iter().filter(|l| l.ch != ' ').count();
    // The line stands where its longest piece stands, not where a raised figure does.
    let (base, size) = pieces.iter().max_by_key(|p| letters(p)).map_or((0.0, 1.0), |p| (p.base, p.size));
    Stretch {
        x0: pieces.iter().fold(f32::MAX, |m, p| m.min(p.x0)),
        x1: pieces.iter().fold(f32::MIN, |m, p| m.max(p.x1)),
        count: pieces.iter().map(letters).sum(),
        base,
        size,
        pieces,
    }
}

/// The size most letters have.
fn usual_size(stretches: &[Stretch]) -> f32 {
    let mut sizes: Vec<(f32, usize)> = stretches.iter().map(|s| (s.size, s.count)).collect();
    sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = sizes.iter().map(|s| s.1).sum::<usize>() / 2;
    let mut seen = 0;
    sizes.iter().find(|s| { seen += s.1; seen > half }).map_or(10.0, |s| s.0)
}

/// Takes out the numbers that stand beside the text (the pages of an older edition, every fifth line), so that they
/// do not come between its lines; and says whether those joined to the ends of lines are to be cut off them, which is
/// done a column at a time (`columns`, `cut_off`): not on a page with few lines, nor in a list of contents. On a page
/// of two columns where one has nearly all the long lines, nothing is taken out here.
fn margins(all: Vec<Stretch>, usual: f32) -> (Vec<Stretch>, Vec<Stretch>, bool) {
    let long = || all.iter().filter(|s| s.count >= 25);
    let many = long().count();
    if many < 8 {
        return (all, Vec::new(), false);
    }
    let edge = |mut at: Vec<f32>| {
        at.sort_by(f32::total_cmp);
        at[at.len() / 10]
    };
    let left = edge(long().map(|s| s.x0).collect());
    let right = -edge(long().map(|s| -s.x1).collect());
    // A long line wholly outside these edges is of a column beside the one with nearly all the long lines, whose edges
    // they are: what stands outside them is that column's text ("4.1 Data"), not numbers beside the text. The numbers
    // joined to the lines of each column are still cut off them, by its own edges.
    if long().any(|s| s.x1 <= left || s.x0 >= right) {
        return (all, Vec::new(), true);
    }
    let aside = |s: &Stretch| {
        let outside = s.x1 < left - 0.3 * usual || s.x0 > right + 0.3 * usual;
        let number = s.pieces.iter().flat_map(|p| &p.letters).any(|l| l.ch.is_ascii_digit());
        outside && s.count <= 8 && (number || s.count <= 2)
    };
    let count = all.iter().filter(|s| aside(s)).count();
    // In a list of contents nearly every line ends in a number: there they belong to the lines.
    if count * 5 > all.len() * 2 {
        return (all, Vec::new(), false);
    }
    let (beside, body): (Vec<_>, Vec<_>) = all.into_iter().partition(aside);
    (body, beside, true)
}

/// The left and right edges of a column, each where most of its long lines keep to it; none where they keep to none (in
/// ragged lines).
type Edges = (Option<f32>, Option<f32>);

/// The edges of a part of the page by its own long lines; None where it has too few to tell. A long line wholly to one
/// side of the others' edges is of another column, which `columns` could not part from this one: then the part has no
/// edges, for they would be one column's, and what stands outside them may be the other's text ("3 Results", "E = mc2").
fn edges(part: &[Stretch], usual: f32) -> Option<Edges> {
    let long: Vec<(f32, f32)> = part.iter().filter(|s| s.count >= 25).map(|s| (s.x0, s.x1)).collect();
    if long.len() < 8 {
        return None;
    }
    let middle = |mut at: Vec<f32>| {
        at.sort_by(f32::total_cmp);
        at[at.len() / 2]
    };
    let (left, right) = (middle(long.iter().map(|s| s.0).collect()), middle(long.iter().map(|s| s.1).collect()));
    if long.iter().any(|&(x0, x1)| x1 <= left || x0 >= right) {
        return Some((None, None));
    }
    let even = |edge: f32, at: fn(&(f32, f32)) -> f32| long.iter().filter(|s| (at(s) - edge).abs() <= 0.5 * usual).count() * 2 >= long.len();
    Some((even(left, |s| s.0).then_some(left), even(right, |s| s.1).then_some(right)))
}

/// Cuts the numbers printed just outside a column ("980a 21." a fraction of a letter beyond the line's end) off the
/// lines they were joined to: a run of at most eight letters with a figure among them, at the start or the end of a
/// line, wholly past the column's edge (`edges`), with a space between it and the rest of the line, which keeps to that
/// edge. Where the column has no edge on a side, nothing is cut there.
fn cut_off(body: Vec<Stretch>, (left, right): Edges, usual: f32) -> (Vec<Stretch>, Vec<Stretch>) {
    if left.is_none() && right.is_none() {
        return (body, Vec::new());
    }
    let past = 0.15 * usual;
    // The rest of a line a number is cut from keeps to the edge, give or take as much as `edges` allows: what stands past
    // the end of a line that runs past the edge is the line's, figure or none.
    let keeps = 0.5 * usual;
    let number = |run: &[Letter]| run.len() <= 8 && run.iter().any(|l| l.ch.is_ascii_digit());
    let (mut kept, mut cut) = (Vec::with_capacity(body.len()), Vec::new());
    for s in body {
        let mut seen: Vec<Letter> = s.pieces.iter().flat_map(|p| p.letters.iter().copied()).filter(|l| l.ch != ' ').collect();
        seen.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let behind = seen.iter().rev().take_while(|l| right.is_some_and(|r| l.x0 > r + past)).count();
        let ahead = seen.iter().take_while(|l| left.is_some_and(|e| l.x1 < e - past)).count();
        // A number on its own just outside the column: too near it for `margins`, but not of the text either.
        if (behind == seen.len() || ahead == seen.len()) && !seen.is_empty() && number(&seen) {
            cut.push(s);
            continue;
        }
        // A cut falls only where a space stands between two letters, drawn or left, never inside a word: the end of
        // "approximately 2019" past the edge is not cut into "approximate" and "ly 2019".
        let spaces: Vec<f32> = s.pieces.iter().flat_map(|p| &p.letters).filter(|l| l.ch == ' ').map(|l| l.x0.midpoint(l.x1)).collect();
        let spaced = |a: &Letter, b: &Letter| {
            let between = |m: f32| a.x0.midpoint(a.x1) < m && m < b.x0.midpoint(b.x1);
            b.x0 - a.x1 > SPACE * a.size.min(b.size) || spaces.iter().any(|&m| between(m))
        };
        let n = seen.len();
        let from = (behind > 0
            && behind < n
            && number(&seen[n - behind..])
            && spaced(&seen[n - behind - 1], &seen[n - behind])
            && right.is_some_and(|r| seen[n - behind - 1].x1 <= r + keeps))
        .then(|| seen[n - behind].x0);
        let to = (ahead > 0
            && ahead + behind < n
            && number(&seen[..ahead])
            && spaced(&seen[ahead - 1], &seen[ahead])
            && left.is_some_and(|e| seen[ahead].x0 >= e - keeps))
        .then(|| seen[ahead].x0);
        if from.is_none() && to.is_none() {
            kept.push(s);
            continue;
        }
        // Each letter, a space as much as any, goes where it stands: before the run at the start, in the line, or
        // after the run at the end.
        let (mut start, mut end) = (Vec::new(), Vec::new());
        let mut pieces = Vec::new();
        for piece in s.pieces {
            let mut line = Vec::new();
            for l in piece.letters {
                if to.is_some_and(|x| l.x0 < x) {
                    start.push(l);
                } else if from.is_some_and(|x| l.x0 >= x) {
                    end.push(l);
                } else {
                    line.push(l);
                }
            }
            pieces.extend(piece_of(line));
        }
        if !pieces.is_empty() {
            kept.push(stretch(pieces));
        }
        for mut run in [start, end] {
            run.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            cut.extend(piece_of(run).map(|p| stretch(vec![p])));
        }
    }
    (kept, cut)
}

/// A piece of these letters, which follow each other; None when they are only spaces.
fn piece_of(mut letters: Vec<Letter>) -> Option<Piece> {
    let first = letters.iter().position(|l| l.ch != ' ')?;
    letters.drain(..first);
    let x1 = letters.iter().filter(|l| l.ch != ' ').fold(f32::MIN, |m, l| m.max(l.x1));
    let l = letters[0];
    Some(Piece { x0: l.x0, x1, base: l.base, size: l.size, letters })
}

/// Reads the columns one after the other; what crosses them (a title, a wide note) stands between. Where numbers are to
/// be cut off the lines (`around` is not None), those joined to the lines of each column from its margin are cut off
/// them by that column's own edges, and go to `beside`: by the edges of the whole page, those of the column with more
/// lines, every short line of the other with a figure in it would count as a number beside the text. A part with too
/// few long lines to tell its edges (the paragraphs above and below a list in two columns) keeps to those of the part
/// it is in, `around`.
fn columns(mut all: Vec<Stretch>, usual: f32, depth: usize, around: Option<Edges>, out: &mut Vec<Vec<Piece>>, beside: &mut Vec<Stretch>) {
    let sides = around.map(|outer| edges(&all, usual).unwrap_or(outer));
    if depth < 5 && all.len() >= 6 {
        all.sort_by(|a, b| a.base.total_cmp(&b.base));
        if let Some(parts) = split(&all, usual) {
            for part in parts {
                let part = part.into_iter().map(|i| all[i].clone()).collect();
                columns(part, usual, depth + 1, sides, out, beside);
            }
            return;
        }
    }
    if let Some(sides) = sides {
        let (kept, off) = cut_off(all, sides, usual);
        beside.extend(off);
        all = kept;
    }
    out.extend(rows(all, usual));
}

/// Finds the place across the page where an empty strip divides the most text, and the parts in reading order.
/// `all` goes from the top down.
fn split(all: &[Stretch], usual: f32) -> Option<Vec<Vec<usize>>> {
    let left = all.iter().fold(f32::MAX, |m, s| m.min(s.x0));
    let right = all.iter().fold(f32::MIN, |m, s| m.max(s.x1));
    let width = right - left;
    if width < 12.0 * usual {
        return None;
    }
    let step = (usual / 4.0).max(width / 400.0);
    let mut best = (0, 0.0);
    let mut x = left + 0.12 * width;
    while x < right - 0.12 * width {
        let score = bands(all, x).iter().filter_map(|band| divided(all, band, x, usual)).map(|d| d.2).sum::<usize>();
        if score > best.0 {
            best = (score, x);
        }
        x += step;
    }
    if best.0 == 0 {
        return None;
    }
    let x = best.1;
    let mut parts: Vec<Vec<usize>> = Vec::new();
    let mut whole = Vec::new();
    let mut next = 0;
    for band in bands(all, x) {
        whole.extend(next..band.start);
        next = band.end;
        match divided(all, &band, x, usual) {
            Some((l, r, _)) => parts.extend([std::mem::take(&mut whole), l, r]),
            None => whole.extend(band),
        }
    }
    whole.extend(next..all.len());
    parts.push(whole);
    parts.retain(|p| !p.is_empty());
    Some(parts)
}

/// The runs of stretches, from the top down, that leave this place free.
fn bands(all: &[Stretch], x: f32) -> Vec<std::ops::Range<usize>> {
    let mut bands = Vec::new();
    let mut start = 0;
    for (i, s) in all.iter().enumerate() {
        if s.x0 < x && s.x1 > x {
            if i > start {
                bands.push(start..i);
            }
            start = i + 1;
        }
    }
    if all.len() > start {
        bands.push(start..all.len());
    }
    bands
}

/// The two sides of a band when they are columns of text, and how much text the strip divides. Speakers' names beside
/// a dialogue and page numbers beside a list of contents are no columns.
fn divided(all: &[Stretch], band: &std::ops::Range<usize>, x: f32, usual: f32) -> Option<(Vec<usize>, Vec<usize>, usize)> {
    let (l, r): (Vec<usize>, Vec<usize>) = band.clone().partition(|&i| all[i].x1 <= x);
    if l.len() < 3 || r.len() < 3 {
        return None;
    }
    let side = |of: &[usize]| {
        let x0 = of.iter().fold(f32::MAX, |m, &i| m.min(all[i].x0));
        let x1 = of.iter().fold(f32::MIN, |m, &i| m.max(all[i].x1));
        (x0, x1, of.iter().map(|&i| all[i].count).sum::<usize>())
    };
    let ((l0, l1, ln), (r0, r1, rn)) = (side(&l), side(&r));
    let (lw, rw) = (l1 - l0, r1 - r0);
    let text = ln >= 8 * l.len() && rn >= 8 * r.len();
    (text && r0 - l1 >= 0.7 * usual && lw.min(rw) >= 0.33 * lw.max(rw)).then(|| (l, r, ln.min(rn)))
}

/// The lines of one column from the top down, each as its pieces from left to right.
fn rows(all: Vec<Stretch>, usual: f32) -> Vec<Vec<Piece>> {
    // Small signs standing alone and large initials are put to the lines once those are there.
    let initial = |s: &Stretch| s.count <= 2 && s.size >= INITIAL * usual;
    let (loose, mut main): (Vec<_>, Vec<_>) = all.into_iter().partition(|s| s.count <= 3 && s.size < 0.85 * usual || initial(s));
    main.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut rows: Vec<Vec<Stretch>> = Vec::new();
    let clear = |row: &[Stretch], s: &Stretch| row.iter().all(|o| s.x0.max(o.x0) - s.x1.min(o.x1) > -0.3 * s.size || in_gap(o, s));
    for s in main {
        let place = rows.iter().rev().take(4).position(|row| {
            let (base, size) = (row[0].base, row[0].size.max(s.size));
            (base - s.base).abs() <= 0.3 * size && clear(row, &s)
        });
        match place {
            Some(back) => {
                let at = rows.len() - 1 - back;
                rows[at].push(s);
            }
            None => rows.push(vec![s]),
        }
    }
    for s in loose {
        let first = initial(&s);
        let place = rows.iter().position(|row| {
            let o = &row[0];
            if first {
                // An initial belongs to the first of the lines it stands beside.
                o.x1 > s.x1 && o.base > s.base - 0.75 * s.size && o.base <= s.base + 0.3 * usual && o.size * INITIAL <= s.size
            } else {
                // A raised or lowered sign at a line of larger type; or a short word of a line in type as small as its
                // own (a note's "of", a running head's "ON" and its page's number), set apart by wide spaces.
                let sign = (-0.3 * o.size..=0.65 * o.size).contains(&(o.base - s.base)) && s.size < 0.85 * o.size;
                let word = (o.base - s.base).abs() <= 0.12 * o.size && s.size >= 0.85 * o.size && o.size >= 0.85 * s.size;
                (sign || word) && clear(row, &s)
            }
        });
        match place {
            Some(at) => rows[at].push(s),
            None => rows.push(vec![s]),
        }
    }
    rows.sort_by(|a, b| a[0].base.total_cmp(&b[0].base));
    let across = |row: Vec<Stretch>| {
        let mut pieces: Vec<Piece> = row.into_iter().flat_map(|s| s.pieces).collect();
        pieces.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // A short piece that stands where another has only a space goes in among that one's letters, where it stands.
        let mut i = 0;
        while i < pieces.len() {
            let host = (0..pieces.len()).find(|&j| {
                let (p, h) = (&pieces[i], &pieces[j]);
                let short = p.letters.iter().filter(|l| l.ch != ' ').count() <= 3;
                j != i && short && h.x0 < p.x0 && p.x1 < h.x1 && !covered(h, p.x0, p.x1, p.size)
            });
            match host {
                Some(j) => {
                    let p = pieces.remove(i);
                    let host = &mut pieces[if j > i { j - 1 } else { j }];
                    let at = host.letters.iter().position(|l| l.x0 >= p.x0).unwrap_or(host.letters.len());
                    host.letters.splice(at..at, p.letters);
                }
                None => i += 1,
            }
        }
        pieces
    };
    rows.into_iter().map(across).collect()
}

/// Whether a letter of the piece (not a space) stands across this stretch of its line.
fn covered(piece: &Piece, x0: f32, x1: f32, size: f32) -> bool {
    piece.letters.iter().any(|l| l.ch != ' ' && l.x0 < x1 - 0.05 * size && l.x1 > x0 + 0.05 * size)
}

/// Whether a short word was drawn on its own where the line of another stretch has only a space: the hidden words of
/// some scans draw a space over the place of a word, and the word apart ("The remainder the sentence" and "of").
fn in_gap(o: &Stretch, s: &Stretch) -> bool {
    let level = (o.base - s.base).abs() <= 0.12 * o.size.max(s.size);
    s.count <= 3 && level && o.x0 < s.x0 && s.x1 < o.x1 && !o.pieces.iter().any(|p| covered(p, s.x0, s.x1, s.size))
}

/// Writes a line: its characters with their boxes, and spaces where the file has one or where a gap is wide enough.
fn set(pieces: Vec<Piece>) -> Vec<Set> {
    let letters: Vec<Letter> = pieces.into_iter().flat_map(|p| p.letters).collect();
    let seen: Vec<&Letter> = letters.iter().filter(|l| l.ch != ' ').collect();
    let mut gaps: Vec<f32> = seen.windows(2).map(|w| (w[1].x0 - w[0].x1) / w[0].size.min(w[1].size)).collect();
    gaps.sort_by(f32::total_cmp);
    // In a spaced-out heading every letter stands apart, and only the wider gaps are spaces.
    let usual = gaps.get(gaps.len() / 2).copied().unwrap_or(0.0);
    let space = if usual > 0.08 && gaps.len() > 3 { usual * 1.8 + 0.05 } else { SPACE };
    let mut line: Vec<Set> = Vec::with_capacity(letters.len() + 8);
    let mut last: Option<Letter> = None;
    let mut asked = false;
    for l in letters {
        if l.ch == ' ' {
            asked = true;
            continue;
        }
        let top = |l: &Letter| (l.base - 0.78 * l.size, l.base + 0.24 * l.size);
        if let Some(last) = last {
            let gap = l.x0 - last.x1;
            let after_initial = last.size >= INITIAL * l.size;
            let apart = gap > space * last.size.min(l.size);
            if if after_initial { gap > 0.6 * l.size } else { asked || apart } {
                let smaller = if last.size < l.size { &last } else { &l };
                let (y0, y1) = top(smaller);
                line.push((' ', [last.x1, y0, l.x0.max(last.x1), y1]));
            }
        }
        let (y0, y1) = top(&l);
        line.push((l.ch, [l.x0, y0, l.x1, y1]));
        last = Some(l);
        asked = false;
    }
    line
}

#[cfg(test)]
mod tests {
    use super::read;
    use crate::glyphs::{Mark, Marks};
    use crate::{Book, made};

    /// The letters of a line as a page draws them, from `x` on the baseline at `base`: type of ten points, every letter
    /// six points wide, and a space as wide.
    fn drawn(words: &str, x: f32, base: f32) -> Vec<Mark> {
        words
            .chars()
            .enumerate()
            .map(|(i, ch)| {
                let at = x + 6.0 * i as f32;
                Mark { ch, from: (at, base), to: (at + 6.0, base), size: 10.0 }
            })
            .collect()
    }

    /// The text of a page that draws these lines one after the other.
    fn text_of(lines: &[Vec<Mark>]) -> String {
        read(Marks { marks: lines.concat(), size: (600.0, 800.0) }).text
    }

    #[test]
    fn a_short_line_with_a_figure_stays_in_its_column() {
        // Two columns, the right one a line longer, so that the edges most long lines of the page keep to are its; in the
        // left one a heading with a figure in it, which is no number in a margin.
        let mut lines = Vec::new();
        for i in 0..11 {
            let words = if i == 5 { "3 Results".to_owned() } else { format!("left {i:02} abcdefghij klmnopqrstuvwxyz") };
            lines.push(drawn(&words, 50.0, 70.0 + 14.0 * i as f32));
        }
        for i in 0..11 {
            lines.push(drawn(&format!("right {i:02} abcdefghij klmnopqrstuvwxy"), 300.0, 70.0 + 14.0 * i as f32));
        }
        let text = text_of(&lines);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows.len(), 22, "{text:?}");
        assert_eq!(rows[5], "3 Results", "{text:?}");
        assert_eq!(rows[6], "left 06 abcdefghij klmnopqrstuvwxyz", "{text:?}");
        assert_eq!(rows[11], "right 00 abcdefghij klmnopqrstuvwxy", "{text:?}");
    }

    #[test]
    fn a_number_is_cut_off_only_where_a_space_stands() {
        // Ten lines that end at one edge, one of them with "980a 21." beyond it after a space. Two lines run past the edge
        // themselves: in one, set in a little, "approximately" ends just past it, so that its last letter and "2019" stand
        // wholly beyond it with no space before them; in the other, set out a little, a word ends a letter past the edge
        // and "2019" follows after a space.
        let mut lines: Vec<Vec<Mark>> =
            (0..10).map(|i| drawn(&format!("line {i:02} of the page, long enough to count"), 50.0, 70.0 + 14.0 * i as f32)).collect();
        lines[5] = drawn("line 05 of the page, long enough to count 980a 21.", 50.0, 140.0);
        let over = "and it was made, so we think, approximately 2019";
        lines.push(drawn(over, 46.0, 210.0));
        let past = "line 11 of the page, long enough to count 2019";
        lines.push(drawn(past, 56.0, 224.0));
        let text = text_of(&lines);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows[5], "line 05 of the page, long enough to count", "{text:?}");
        assert_eq!(rows[10], over, "{text:?}");
        assert_eq!(rows[11], past, "{text:?}");
        assert_eq!(rows[12], "980a 21.", "{text:?}");
        assert_eq!(rows.len(), 13, "{text:?}");
    }

    #[test]
    fn short_lines_of_a_column_with_few_long_ones_stay_in_it() {
        // The last page of two columns: twenty long lines on the left; on the right two long lines and two headings with
        // figures in them, so that nearly every long line of the page keeps to the left column's edges.
        let mut lines: Vec<Vec<Mark>> =
            (0..20).map(|i| drawn(&format!("left {i:02} abcdefghij klmnopqrstuvwxyz"), 50.0, 70.0 + 14.0 * i as f32)).collect();
        let right = ["4.1 Data", "right 00 abcdefghij klmnopqrstuvwxy", "E = mc2", "right 01 abcdefghij klmnopqrstuvwxy"];
        lines.extend(right.iter().enumerate().map(|(i, words)| drawn(words, 300.0, 70.0 + 14.0 * i as f32)));
        let text = text_of(&lines);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows.len(), 24, "{text:?}");
        assert!(rows[..20].iter().all(|r| r.starts_with("left ")), "{text:?}");
        assert_eq!(&rows[20..], right, "{text:?}");
    }

    #[test]
    fn numbers_are_cut_off_the_lines_above_and_below_a_list_in_two_columns() {
        // Six lines, a list of names in two columns, six lines more: the list parts the page into bands with too few long
        // lines each to tell the column's edges by, and the page's are theirs. A line above the list has "980a 21." joined
        // to it after a space, as the hidden words of a scan have it.
        let prose = |i: usize, base: f32| drawn(&format!("line {i:02} of the page, long enough to count"), 50.0, base);
        let mut lines: Vec<Vec<Mark>> = (0..6).map(|i| prose(i, 70.0 + 14.0 * i as f32)).collect();
        lines[3] = drawn("line 03 of the page, long enough to count 980a 21.", 50.0, 112.0);
        let names = [("Anaxagoras", "Parmenides"), ("Empedocles", "Pythagoras"), ("Heraclitus", "Democritus")];
        for (i, (left, right)) in names.into_iter().enumerate() {
            let base = 154.0 + 14.0 * i as f32;
            lines.push(drawn(left, 50.0, base));
            lines.push(drawn(right, 200.0, base));
        }
        lines.extend((6..12).map(|i| prose(i, 196.0 + 14.0 * (i - 6) as f32)));
        let text = text_of(&lines);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows[3], "line 03 of the page, long enough to count", "{text:?}");
        assert_eq!(&rows[6..12], ["Anaxagoras", "Empedocles", "Heraclitus", "Parmenides", "Pythagoras", "Democritus"], "{text:?}");
        assert_eq!(rows[12], "line 06 of the page, long enough to count", "{text:?}");
        assert_eq!(rows[18], "980a 21.", "{text:?}");
        assert_eq!(rows.len(), 19, "{text:?}");
    }

    #[test]
    fn short_words_set_apart_stay_in_their_lines() {
        let book = Book::from_bytes(made::drawn_apart()).expect("it opens");
        let text = book.text(0).text;
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "70 ARISTOTLE ON HIS PREDECESSORS.", "{text:?}");
        assert_eq!(lines[7], "2 The remainder of the sentence, which is not commented", "{text:?}");
        assert_eq!(lines[8], "The remainder of the sentence, which is not", "{text:?}");
        assert_eq!(lines[9], "upon by Alexander.", "{text:?}");
        assert_eq!(lines.len(), 10, "{text:?}");
    }
}
