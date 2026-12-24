use std::sync::Arc;
fn main() {
    let cache = which_model::cache::Cache::new(std::env::args().nth(1).unwrap().into());
    let t = std::time::Instant::now();
    let rx = which_model::fetch::start(
        &cache,
        Arc::new(which_model::fetch::Web::new()),
        which_model::sources::ALL.iter().collect(),
        jiff::Timestamp::now(),
        false,
    );
    while let Ok(d) = rx.recv() {
        let e = cache.load(d.source.id);
        println!(
            "{:5.1}s {:18} rows={:<5} {}",
            t.elapsed().as_secs_f32(),
            d.source.id,
            e.map_or(0, |e| e.parsed_count),
            d.error.unwrap_or_default()
        );
    }
}
