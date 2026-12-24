fn main() {
    let cache = which_model::cache::Cache::new(std::env::args().nth(1).unwrap().into());
    let t = std::time::Instant::now();
    let b = which_model::board::Board::load(&cache, jiff::Timestamp::now());
    println!("load {:?}", t.elapsed());
    println!("{:?}\nclose {:?}", b.coding.pick, b.coding.close);
    for (i, r) in b.coding.ranking.iter().take(12).enumerate() {
        println!(
            "{:2} {:24} {:12} {}/4 lost {} {:?}",
            i + 1,
            r.name,
            r.vendor,
            r.coding_sources,
            r.lost,
            r.scores
                .iter()
                .map(|c| c.score.value.round())
                .collect::<Vec<_>>()
        );
    }
    println!(
        "too new: {:?}",
        b.too_new
            .iter()
            .map(|r| (&r.name, r.released.unwrap().to_string(), r.scores.len()))
            .collect::<Vec<_>>()
    );
    println!("unmatched: {:?}", b.unmatched);
    println!("LAUNCHES");
    for l in b.launches.iter().take(14) {
        println!(
            "{} {:?} {:?} | {} {}",
            l.date,
            l.lab,
            l.models.iter().map(|m| &m.name).collect::<Vec<_>>(),
            l.title,
            l.url
        );
    }
    println!("RUMORS");
    for r in &b.rumors {
        println!(
            "{:?} {} {} via {} | {} {}",
            r.stage, r.name, r.first_at, r.first_source, r.title, r.posts
        );
    }
    println!("REPORTS");
    for r in b.reports(35).iter().take(40) {
        println!(
            "{} {:?} {} {:?} {:?}",
            r.at,
            r.points,
            r.source,
            r.title,
            r.models.iter().map(|m| &m.name).collect::<Vec<_>>()
        );
    }
}
