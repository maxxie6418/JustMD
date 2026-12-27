use super::{Face, Ink, Scene, Shape, identifier, label, scene, stroke, width};

#[derive(Default)]
struct Timeline<'a> {
    parties: Vec<Party<'a>>,
    events: Vec<Event>,
    numbered: bool,
}

struct Party<'a> {
    id: &'a str,
    name: &'a str,
    actor: bool,
}

struct Event {
    from: usize,
    to: usize,
    kind: Kind,
    title: String,
}

enum Kind {
    Note,
    Send { dashed: bool, arrow: bool },
}

impl<'a> Timeline<'a> {
    fn party(&mut self, id: &'a str) -> Option<usize> {
        if let Some(i) = self.parties.iter().position(|p| p.id == id) {
            return Some(i);
        }
        if self.parties.len() >= 12 {
            return None;
        }
        self.parties.push(Party {
            id,
            name: id,
            actor: false,
        });
        Some(self.parties.len() - 1)
    }

    fn parse(body: &[&'a str]) -> Option<Self> {
        let mut timeline = Self::default();
        let mut number = 0;
        for &statement in body {
            if statement == "autonumber" && timeline.events.is_empty() {
                timeline.numbered = true;
                continue;
            }
            if let Some((kind, mut rest)) = statement.split_once(char::is_whitespace)
                && matches!(kind, "participant" | "actor")
            {
                let id = identifier(&mut rest)?;
                let name = if rest.is_empty() {
                    id
                } else {
                    label(rest.strip_prefix("as ")?)?
                };
                let index = timeline.party(id)?;
                timeline.parties[index] = Party {
                    id,
                    name,
                    actor: kind == "actor",
                };
                continue;
            }
            let (mut route, message) = statement.split_once(':')?;
            let text = label(message)?;
            let event = if let Some(mut rest) = route
                .strip_prefix("Note over ")
                .or_else(|| route.strip_prefix("note over "))
            {
                let from = timeline.party(identifier(&mut rest)?)?;
                let to = if let Some(after) = rest.strip_prefix(',') {
                    rest = after;
                    timeline.party(identifier(&mut rest)?)?
                } else {
                    from
                };
                if !rest.is_empty() {
                    return None;
                }
                Event {
                    from,
                    to,
                    kind: Kind::Note,
                    title: text.to_owned(),
                }
            } else {
                let from = timeline.party(identifier(&mut route)?)?;
                let arrow = ["-->>", "->>", "-->", "->"]
                    .into_iter()
                    .find(|s| route.starts_with(*s))?;
                route = &route[arrow.len()..];
                let to = timeline.party(identifier(&mut route)?)?;
                if !route.is_empty() {
                    return None;
                }
                number += 1;
                let title = if timeline.numbered {
                    format!("{number}. {text}")
                } else {
                    text.to_owned()
                };
                Event {
                    from,
                    to,
                    kind: Kind::Send {
                        dashed: arrow.starts_with("--"),
                        arrow: arrow.ends_with(">>"),
                    },
                    title,
                }
            };
            if timeline.events.len() >= 72 {
                return None;
            }
            timeline.events.push(event);
        }
        (!timeline.parties.is_empty()).then_some(timeline)
    }
}

impl Event {
    fn height(&self) -> f32 {
        match self.kind {
            Kind::Note => 46.,
            Kind::Send { .. } if self.from == self.to => 66.,
            _ => 50.,
        }
    }
}

pub(super) fn draw(body: &[&str]) -> Option<Scene> {
    let timeline = Timeline::parse(body)?;
    let mut gap: f32 = 176.;
    for party in &timeline.parties {
        gap = gap.max(width(party.name, 15.) + 56.);
    }
    let mut end_loop = false;
    for event in &timeline.events {
        let distance = event.to.abs_diff(event.from).max(1) as f32;
        gap = gap.max((width(&event.title, 14.) + 48.) / distance);
        if event.from == event.to
            && event.to + 1 == timeline.parties.len()
            && matches!(event.kind, Kind::Send { .. })
        {
            end_loop = true;
        }
    }
    let gap = gap.min(334.);
    let height = 82. + timeline.events.iter().map(Event::height).sum::<f32>();
    let width = gap * timeline.parties.len() as f32 + if end_loop { gap / 2. } else { 0. };
    let mut canvas = scene(width, height)?;
    let center = |i: usize| (i as f32 + 0.5) * gap;
    for (i, party) in timeline.parties.iter().enumerate() {
        let name = party.name;
        let x = center(i);
        let w = (super::width(name, 15.) + 46.).clamp(114., gap - 24.);
        canvas.line(x, 52., x, height - 14., 1.3, Ink::Muted, true);
        canvas.shape(
            Shape::Round,
            x - w / 2.,
            12.,
            w,
            40.,
            1.3,
            Ink::Accent,
            Ink::Tint,
        );
        let left = x - w / 2.;
        let inset = if party.actor {
            let head = left + 18.;
            canvas.shape(
                Shape::Ellipse,
                head - 4.,
                21.,
                8.,
                8.,
                1.4,
                Ink::Accent,
                Ink::Clear,
            );
            for (x1, y1, x2, y2) in [
                (0., 29., 0., 36.),
                (-7., 32., 7., 32.),
                (0., 36., -6., 43.),
                (0., 36., 6., 43.),
            ] {
                canvas.line(head + x1, y1, head + x2, y2, 1.5, Ink::Accent, false);
            }
            28.
        } else {
            5.
        };
        canvas.text(
            name,
            left + inset,
            12.,
            w - inset - 5.,
            40.,
            15.,
            Face::Bold,
            Ink::Text,
        );
    }
    let mut y = 58.;
    for event in &timeline.events {
        let x = center(event.from);
        let u = center(event.to);
        let mid = (x + u) / 2.;
        match event.kind {
            Kind::Note => {
                let w = (x - u).abs() + gap - 24.;
                canvas.shape(
                    Shape::Round,
                    mid - w / 2.,
                    y + 6.,
                    w,
                    34.,
                    1.,
                    Ink::Border,
                    Ink::Panel,
                );
                canvas.text(
                    &event.title,
                    mid - w / 2. + 5.,
                    y + 6.,
                    w - 10.,
                    34.,
                    14.,
                    Face::Regular,
                    Ink::Text,
                );
            }
            Kind::Send { dashed, arrow } => {
                let line = y + 31.;
                let (left, w) = if x == u {
                    stroke(
                        &mut canvas,
                        &[
                            (x, line),
                            (x + 58., line),
                            (x + 58., line + 23.),
                            (x, line + 23.),
                        ],
                        1.6,
                        dashed,
                        arrow,
                    );
                    (x + 6., gap - 12.)
                } else {
                    stroke(&mut canvas, &[(x, line), (u, line)], 1.6, dashed, arrow);
                    (x.min(u) + 8., (x - u).abs() - 16.)
                };
                // Cover other lifelines under the label for non-adjacent calls.
                if event.from.abs_diff(event.to) > 1 {
                    canvas.shape(
                        Shape::Rect,
                        left,
                        y + 4.,
                        w,
                        24.,
                        0.,
                        Ink::Clear,
                        Ink::Paper,
                    );
                }
                canvas.text(
                    &event.title,
                    left,
                    y + 4.,
                    w,
                    24.,
                    14.,
                    Face::Regular,
                    Ink::Text,
                );
            }
        }
        y += event.height();
    }
    Some(canvas)
}
