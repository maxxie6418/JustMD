use super::{Face, Ink, Point, Scene, Shape, identifier, label, scene, stroke, width};

struct Node<'a> {
    id: &'a str,
    title: &'a str,
    shape: Shape,
    rank: usize,
    center: Point,
    size: Point,
}

struct Edge<'a> {
    from: usize,
    to: usize,
    label: &'a str,
    arrow: bool,
    dashed: bool,
    weight: f32,
}

const BOXES: [(&str, &str, Shape); 6] = [
    ("([", "])", Shape::Capsule),
    ("((", "))", Shape::Ellipse),
    ("[", "]", Shape::Rect),
    ("(", ")", Shape::Round),
    ("{", "}", Shape::Diamond),
    ("", "", Shape::Round),
];

fn node<'a>(input: &mut &'a str, nodes: &mut Vec<Node<'a>>) -> Option<usize> {
    let id = identifier(input)?;
    if matches!(
        id,
        "end" | "subgraph" | "class" | "style" | "click" | "classDef" | "linkStyle"
    ) {
        return None;
    }
    let existing = nodes.iter().position(|n| n.id == id);
    for (open, close, shape) in BOXES {
        let Some(rest) = input.strip_prefix(open) else {
            continue;
        };
        let title = if open.is_empty() {
            if let Some(index) = existing {
                return Some(index);
            }
            id
        } else {
            let rest = rest.trim_start();
            let (text, suffix) = if let Some(quoted) = rest.strip_prefix('"') {
                let (label, after) = quoted.split_once('"')?;
                (label, after.trim_start().strip_prefix(close)?)
            } else {
                rest.split_once(close)?
            };
            *input = suffix.trim_start();
            label(text)?
        };
        let n = Node {
            id,
            title,
            shape,
            rank: 0,
            center: (0., 0.),
            size: (0., 0.),
        };
        if let Some(i) = existing {
            nodes[i] = n;
            return Some(i);
        }
        if nodes.len() == 48 {
            return None;
        }
        nodes.push(n);
        return Some(nodes.len() - 1);
    }
    None
}

fn group<'a>(input: &mut &'a str, nodes: &mut Vec<Node<'a>>) -> Option<Vec<usize>> {
    let mut ids = vec![node(input, nodes)?];
    while let Some(rest) = input.strip_prefix('&') {
        *input = rest;
        ids.push(node(input, nodes)?);
    }
    Some(ids)
}

fn connector<'a>(input: &mut &'a str) -> Option<(&'a str, bool, bool, f32)> {
    const ARROWS: [&str; 6] = ["-->", "-.->", "==>", "---", "-.-", "==="];
    let (symbol, title, rest) =
        if let Some(symbol) = ARROWS.into_iter().find(|s| input.starts_with(*s)) {
            let after = input[symbol.len()..].trim_start();
            if let Some(after) = after.strip_prefix('|') {
                let (text, tail) = after.split_once('|')?;
                (symbol, label(text)?, tail)
            } else {
                (symbol, "", after)
            }
        } else {
            // Spaced variants e.g. A -- yes --> B and A -. no .-> C.
            let (symbol, text, tail) = [("--", "-->"), ("-.", ".->"), ("==", "==>")]
                .into_iter()
                .find_map(|(start, end)| {
                    let (text, tail) = input.strip_prefix(start)?.split_once(end)?;
                    Some((end, text, tail))
                })?;
            (symbol, label(text)?, tail)
        };
    *input = rest.trim_start();
    Some((
        title,
        symbol.ends_with('>'),
        symbol.contains('.'),
        if symbol.starts_with('=') { 2.5 } else { 1.5 },
    ))
}

fn parse<'a>(body: &[&'a str]) -> Option<(Vec<Node<'a>>, Vec<Edge<'a>>)> {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for mut input in body.iter().copied() {
        let mut prev = group(&mut input, &mut nodes)?;
        while !input.is_empty() {
            let (label, arrow, dashed, weight) = connector(&mut input)?;
            let next = group(&mut input, &mut nodes)?;
            for &from in &prev {
                for &to in &next {
                    if edges.len() >= 72
                        || edges.iter().any(|e: &Edge| e.from == from && e.to == to)
                    {
                        return None;
                    }
                    edges.push(Edge {
                        from,
                        to,
                        label,
                        arrow,
                        dashed,
                        weight,
                    });
                }
            }
            prev = next;
        }
    }
    (!nodes.is_empty()).then_some((nodes, edges))
}

// Longest-path ranks in topological order. For a cycle, start with the first
// remaining node of lowest in-degree and route the back edge in a side lane.
fn ranks(nodes: &mut [Node], edges: &[Edge]) -> Vec<Vec<usize>> {
    let mut pending = vec![0usize; nodes.len()];
    for edge in edges {
        pending[edge.to] += 1;
    }
    let mut layers = Vec::new();
    for _ in 0..nodes.len() {
        let Some(i) = (0..nodes.len()).min_by_key(|&i| pending[i]) else {
            break;
        };
        pending[i] = usize::MAX;
        let rank = nodes[i].rank;
        if rank == layers.len() {
            layers.push(Vec::new());
        }
        layers[rank].push(i);
        for e in edges.iter().filter(|e| e.from == i) {
            if pending[e.to] != usize::MAX {
                pending[e.to] -= 1;
                nodes[e.to].rank = nodes[e.to].rank.max(rank + 1);
            }
        }
    }
    layers
}

fn swap((x, y): Point, horizontal: bool) -> Point {
    if horizontal { (x, y) } else { (y, x) }
}

fn box_size(n: &Node) -> Point {
    let w = width(n.title, 15.).min(218.);
    match n.shape {
        Shape::Diamond => ((w * 1.55 + 36.).max(90.), 78.),
        Shape::Ellipse => {
            let side = (w + 26.).clamp(54., 162.);
            (side, side)
        }
        _ => ((w + 32.).max(66.), 42.),
    }
}

fn tag_width(e: &Edge) -> f32 {
    width(e.label, 13.).min(176.) + 12.
}

pub(super) fn draw(body: &[&str], direction: &str) -> Option<Scene> {
    let horizontal = match direction {
        "LR" | "RL" => true,
        "TB" | "TD" | "BT" => false,
        _ => return None,
    };
    let reverse = matches!(direction, "RL" | "BT");
    let (mut nodes, edges) = parse(body)?;
    let layers = ranks(&mut nodes, &edges);
    // Lay out along the flow axis, then swap or mirror at draw time. Nodes
    // within a layer keep their source order and are centered as a group.
    let mut along = 20.;
    let mut extent: f32 = 0.;
    for (rank, layer) in layers.iter().enumerate() {
        let mut depth: f32 = 0.;
        let mut across = 0.;
        for &i in layer {
            let n = &mut nodes[i];
            n.size = swap(box_size(n), horizontal);
            depth = depth.max(n.size.0);
            n.center.1 = across + n.size.1 / 2.;
            across += n.size.1 + 26.;
        }
        across -= 26.;
        extent = extent.max(across);
        for &i in layer {
            nodes[i].center.0 = along + depth / 2.;
            nodes[i].center.1 -= across / 2.;
        }
        let mut gap: f32 = 44.;
        for e in &edges {
            if nodes[e.from].rank == rank && nodes[e.to].rank == rank + 1 && !e.label.is_empty() {
                gap = gap.max(if horizontal { tag_width(e) + 36. } else { 60. });
                if !horizontal {
                    extent = extent.max(across + tag_width(e));
                }
            }
        }
        along += depth + if rank + 1 == layers.len() { 20. } else { gap };
    }
    let forward = |e: &Edge| nodes[e.from].rank + 1 == nodes[e.to].rank;
    let lane_width = |e: &Edge| {
        if horizontal || e.label.is_empty() {
            32.
        } else {
            tag_width(e) + 8.
        }
    };
    let mut across = 12. + extent;
    let breadth = across
        + edges
            .iter()
            .filter(|e| !forward(e))
            .map(lane_width)
            .sum::<f32>()
        + 12.;
    if horizontal {
        // A label on a short self-loop can be wider than the only node.
        for edge in &edges {
            along = along.max(tag_width(edge) + 12.);
        }
    }
    let (w, h) = swap((along, breadth), horizontal);
    let mut canvas = scene(w, h)?;
    let point = |a: f32, b: f32| swap((if reverse { along - a } else { a }, b), horizontal);
    let mut labels = Vec::new();
    let axis = 12. + extent / 2.;
    for e in &edges {
        let (a, b) = (&nodes[e.from], &nodes[e.to]);
        let x = a.center.0 + a.size.0 / 2.;
        let y = axis + a.center.1;
        let u = b.center.0 - b.size.0 / 2.;
        let v = axis + b.center.1;
        let pos = if forward(e) {
            stroke(
                &mut canvas,
                &[
                    point(x, y),
                    point(x + 12., y),
                    point(u - 12., v),
                    point(u, v),
                ],
                e.weight,
                e.dashed,
                e.arrow,
            );
            point((x + u) / 2., (y + v) / 2.)
        } else {
            across += lane_width(e) / 2.;
            stroke(
                &mut canvas,
                &[
                    point(x, y),
                    point(x + 12., y),
                    point(x + 12., across),
                    point(u - 12., across),
                    point(u - 12., v),
                    point(u, v),
                ],
                e.weight,
                e.dashed,
                e.arrow,
            );
            let pos = point((x + u) / 2., across);
            across += lane_width(e) / 2.;
            pos
        };
        if !e.label.is_empty() {
            labels.push((e, pos));
        }
    }
    for (e, (x, y)) in labels {
        let w = tag_width(e);
        let x = x.clamp(w / 2., canvas.width - w / 2.);
        canvas.shape(
            Shape::Round,
            x - w / 2.,
            y - 10.,
            w,
            20.,
            0.,
            Ink::Clear,
            Ink::Paper,
        );
        canvas.text(
            e.label,
            x - w / 2.,
            y - 10.,
            w,
            20.,
            13.,
            Face::Regular,
            Ink::Accent,
        );
    }
    for n in nodes {
        let (x, y) = point(n.center.0, axis + n.center.1);
        let (w, h) = swap(n.size, horizontal);
        let (outline, fill, text_width) = match n.shape {
            Shape::Diamond => (Ink::Accent, Ink::Tint, w * 0.65),
            Shape::Ellipse => (Ink::Accent, Ink::Tint, w - 16.),
            _ => (Ink::Border, Ink::Panel, w - 14.),
        };
        canvas.shape(n.shape, x - w / 2., y - h / 2., w, h, 1.6, outline, fill);
        canvas.text(
            n.title,
            x - text_width / 2.,
            y - 12.,
            text_width,
            24.,
            15.,
            Face::Regular,
            Ink::Text,
        );
    }
    Some(canvas)
}
