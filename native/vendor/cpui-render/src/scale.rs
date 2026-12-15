//! Scaling RGBA images, as images and color emoji are drawn at other sizes.

/// Scales the `width` × `height` pixels at `(x, y)` of `rgba`, straight RGBA rows `stride` pixels
/// wide, to `size`.
///
/// Each pixel is the average of the source area it covers, partly covered pixels weighing as much
/// as they are covered, and colors weighing by alpha so that clear pixels do not darken edges.
/// Along an axis that grows, each pixel takes the nearest source pixel, as an image drawn larger
/// does.
///
/// # Panics
///
/// Panics if the area lies outside `rgba`.
pub fn scale_rgba(
    rgba: &[u8],
    stride: u32,
    (x, y, width, height): (u32, u32, u32, u32),
    size: (u32, u32),
) -> Vec<u8> {
    let columns = Spans::new(x, width, size.0);
    let rows = Spans::new(y, height, size.1);
    let pixels = rgba.as_chunks::<4>().0;
    // Premultiplied sums of a source row under each column, kept for the next target row, which
    // may start on the same source row; and of the rows of a target row.
    let (mut row, mut row_at) = (vec![[0.0_f32; 4]; size.0 as usize], None);
    let mut premultiplied = Vec::with_capacity(stride as usize);
    let mut sum = vec![[0.0_f32; 4]; size.0 as usize];
    let mut out = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
    for target in 0..size.1 as usize {
        sum.fill([0.0; 4]);
        let (first, weights) = rows.of(target);
        for (source, &weight) in (first..).zip(weights) {
            if row_at != Some(source) {
                let line = &pixels[source * stride as usize..][..stride as usize];
                premultiplied.clear();
                premultiplied.extend(line.iter().map(|&[r, g, b, a]| {
                    let a = f32::from(a);
                    [f32::from(r) * a, f32::from(g) * a, f32::from(b) * a, a]
                }));
                for (column, pixel) in row.iter_mut().enumerate() {
                    let (first, weights) = columns.of(column);
                    let mut total = [0.0; 4];
                    for (p, weight) in premultiplied[first..].iter().zip(weights) {
                        for (total, channel) in total.iter_mut().zip(p) {
                            *total += channel * weight;
                        }
                    }
                    *pixel = total;
                }
                row_at = Some(source);
            }
            for (total, pixel) in sum.iter_mut().zip(&row) {
                for (total, channel) in total.iter_mut().zip(pixel) {
                    *total += channel * weight;
                }
            }
        }
        for &[r, g, b, a] in &sum {
            let color = |c: f32| if a > 0.0 { (c / a).round() as u8 } else { 0 };
            out.extend([color(r), color(g), color(b), a.round() as u8]);
        }
    }
    out
}

/// Which source pixels along one axis make up each target pixel, and how much each weighs.
struct Spans {
    /// Per target pixel: its first source pixel and the range of its weights.
    spans: Vec<(usize, std::ops::Range<usize>)>,
    weights: Vec<f32>,
}

impl Spans {
    /// `source` pixels from `from` onto `target` pixels.
    fn new(from: u32, source: u32, target: u32) -> Spans {
        let mut spans = Vec::with_capacity(target as usize);
        let mut weights = Vec::new();
        let step = f64::from(source) / f64::from(target);
        for at in 0..target {
            let start = weights.len();
            if step <= 1.0 {
                // The nearest source pixel, as an image drawn larger takes it.
                let source_at = u64::from(at) * u64::from(source) / u64::from(target);
                spans.push((from as usize + source_at as usize, start..start + 1));
                weights.push(1.0);
                continue;
            }
            let (left, right) = (f64::from(at) * step, f64::from(at + 1) * step);
            let first = left.floor() as u32;
            let last = (right.ceil() as u32).min(source);
            for pixel in first..last {
                let covered = right.min(f64::from(pixel + 1)) - left.max(f64::from(pixel));
                weights.push((covered / step) as f32);
            }
            spans.push(((from + first) as usize, start..weights.len()));
        }
        Spans { spans, weights }
    }

    /// The first source pixel of target pixel `at`, and the weights of it and those after it.
    fn of(&self, at: usize) -> (usize, &[f32]) {
        let (first, ref range) = self.spans[at];
        (first, &self.weights[range.clone()])
    }
}
