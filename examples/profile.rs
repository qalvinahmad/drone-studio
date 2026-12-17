//! Where does compile time go for a large fleet?
use drone_studio::{choreo::{assign::assign, shapes}, demo, model::V3};
use std::time::Instant;

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(56_000);
    let p = demo::mega(n);
    let mut forms = vec![];
    for s in &p.scenes {
        let t = Instant::now();
        let mut notes = vec![];
        let f = shapes::build(s, n, &p.limits, &mut notes);
        println!("shape {:<8} {:>8.2?}", s.name, t.elapsed());
        forms.push(f);
    }
    let air: Vec<V3> = p.pads().iter().map(|q| [q[0], q[1], 10.0]).collect();
    let t = Instant::now();
    let _ = assign(&air, &forms[0].points);
    println!("assign air->1 {:>8.2?}", t.elapsed());
    let t = Instant::now();
    let _ = assign(&forms[0].points, &forms[1].points);
    println!("assign 1->2   {:>8.2?}", t.elapsed());
}
