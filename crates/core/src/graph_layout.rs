use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutOptions {
    pub iterations: usize,
    pub seed: u64,
    pub link_distance: f64,
    pub link_strength: f64,
    pub charge_strength: f64,
    pub charge_distance_max: f64,
    pub center_strength: f64,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            center_strength: 0.04,
            charge_distance_max: 400.0,
            charge_strength: 90.0,
            link_strength: 0.6,
            link_distance: 50.0,
            seed: 1,
            iterations: 30,
        }
    }
}

pub fn layout(
    node_ids: &[String],
    links: &[(usize, usize)],
    options: &LayoutOptions,
) -> Vec<(f64, f64)> {
    let count = node_ids.len();
    if count <= 1 {
        return vec![(0.0, 0.0); count];
    }

    let mut seed = if options.seed == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        options.seed
    };
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    let angle_bias = TAU * (seed as f64 / 2.0_f64.powi(64));
    let angle_step = PI * (3.0 - 5.0_f64.sqrt());
    let mut points: Vec<_> = (0..count)
        .map(|i| {
            let radius = 10.0 * (i as f64 + 0.5).sqrt();
            let (sine, cosine) = (i as f64 * angle_step + angle_bias).sin_cos();
            [radius * cosine, radius * sine]
        })
        .collect();

    if options.iterations != 0 {
        let mut degrees = vec![0; count];
        let links: Vec<_> = links
            .iter()
            .copied()
            .filter(|&(a, b)| a != b && a < count && b < count)
            .collect();
        for &(a, b) in &links {
            degrees[a] += 1;
            degrees[b] += 1;
        }
        let mut velocity = vec![[0.0; 2]; count];
        let mut alpha = 1.0;
        let cooling = 0.001_f64.powf(1.0 / 300.0);
        let cutoff_sq = options.charge_distance_max * options.charge_distance_max;
        for _ in 0..options.iterations {
            alpha *= cooling;
            for &(a, b) in &links {
                let delta =
                    [0, 1].map(|k| points[b][k] + velocity[b][k] - (points[a][k] + velocity[a][k]));
                let distance = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
                if distance == 0.0 {
                    continue;
                }
                let impulse =
                    alpha * options.link_strength * (distance - options.link_distance) / distance;
                let total = f64::from(degrees[a] + degrees[b]);
                for (k, component) in delta.into_iter().enumerate() {
                    velocity[a][k] += component * impulse * (f64::from(degrees[b]) / total);
                    velocity[b][k] -= component * impulse * (f64::from(degrees[a]) / total);
                }
            }
            if options.charge_strength != 0.0 && options.charge_distance_max > 0.0 {
                for a in 0..count {
                    for b in a + 1..count {
                        let delta = [0, 1].map(|k| points[b][k] - points[a][k]);
                        let distance_sq = delta[0] * delta[0] + delta[1] * delta[1];
                        if distance_sq >= cutoff_sq {
                            continue;
                        }
                        let impulse = alpha * options.charge_strength / distance_sq.max(1.0);
                        for (k, component) in delta.into_iter().enumerate() {
                            velocity[a][k] -= component * impulse;
                            velocity[b][k] += component * impulse;
                        }
                    }
                }
            }
            for (point, drift) in points.iter_mut().zip(&mut velocity) {
                for (position, speed) in point.iter_mut().zip(drift) {
                    *speed = (*speed - *position * alpha * options.center_strength) * 0.6;
                    *position += *speed;
                }
            }
        }
    }

    let centroid = [0, 1].map(|k| points.iter().map(|point| point[k]).sum::<f64>() / count as f64);
    points
        .into_iter()
        .map(|[x, y]| (x - centroid[0], y - centroid[1]))
        .collect()
}
