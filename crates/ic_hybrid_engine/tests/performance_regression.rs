use std::{
    fs,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use ic_hybrid_engine::{HybridEngine, HybridQueryFilters, HybridQueryRequest, IndexedDocument};
use serde::Serialize;

const TOP_K: u32 = 10;
const CANDIDATE_LIMIT: u32 = 32;
const WARMUP_RUNS: usize = 1;
const MEASURED_RUNS: usize = 5;

#[derive(Serialize)]
struct PerfRunReport {
    warmup_runs: usize,
    measured_runs: usize,
    generated_at_unix_ms: u128,
    datasets: Vec<PerfDatasetReport>,
}

#[derive(Serialize)]
struct PerfDatasetReport {
    dataset_size: usize,
    cases: Vec<PerfCaseReport>,
}

#[derive(Serialize)]
struct PerfCaseReport {
    case_name: String,
    query_kind: String,
    doc_count: usize,
    result_count: usize,
    keyword_candidate_limit: Option<u32>,
    vector_candidate_limit: Option<u32>,
    top_k: Option<u32>,
    avg_micros: u128,
    min_micros: u128,
    max_micros: u128,
}

enum PerfCase {
    SearchLimited,
    HybridKeywordHeavy,
    HybridFallback,
    HybridTagFiltered,
}

fn engine() -> HybridEngine {
    let mut engine = HybridEngine::open_in_memory().expect("db should open");
    engine.migrate().expect("migrations should apply");
    engine
}

fn doc(index: usize, tags: &[&str], embedding: &[f32]) -> IndexedDocument {
    IndexedDocument {
        title: format!("document {index}"),
        snippet: format!("middleware snippet {index}"),
        citation: format!("https://example.com/{index}"),
        content: format!("middleware content {index}"),
        version: Some("15".to_string()),
        section: Some(
            if index.is_multiple_of(2) {
                "routing"
            } else {
                "storage"
            }
            .to_string(),
        ),
        tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
        embedding: embedding.to_vec(),
    }
}

fn seed_engine(engine: &HybridEngine, dataset_size: usize) {
    for index in 0_usize..dataset_size {
        let tags = if index.is_multiple_of(3) {
            ["auth", "routing"]
        } else {
            ["perf", "storage"]
        };
        let embedding = if index.is_multiple_of(5) {
            [1.0, 0.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0, 0.0]
        };
        engine
            .insert_document(&doc(index, &tags, &embedding))
            .expect("documents should insert");
    }
}

fn run_case(engine: &HybridEngine, case: &PerfCase) -> usize {
    match case {
        PerfCase::SearchLimited => engine
            .search(&[1.0, 0.0, 0.0, 0.0], TOP_K, Some(CANDIDATE_LIMIT))
            .expect("search should succeed")
            .len(),
        PerfCase::HybridKeywordHeavy => engine
            .hybrid_query(&HybridQueryRequest {
                query_text: "middleware".to_string(),
                query_embedding: vec![1.0, 0.0, 0.0, 0.0],
                version: Some("15".to_string()),
                top_k: TOP_K,
                keyword_candidate_limit: Some(CANDIDATE_LIMIT),
                vector_candidate_limit: Some(CANDIDATE_LIMIT),
                keyword_weight: None,
                vector_weight: None,
                filters: None,
            })
            .expect("keyword-heavy query should succeed")
            .len(),
        PerfCase::HybridFallback => engine
            .hybrid_query(&HybridQueryRequest {
                query_text: "miss".to_string(),
                query_embedding: vec![1.0, 0.0, 0.0, 0.0],
                version: Some("15".to_string()),
                top_k: TOP_K,
                keyword_candidate_limit: Some(CANDIDATE_LIMIT),
                vector_candidate_limit: Some(CANDIDATE_LIMIT),
                keyword_weight: None,
                vector_weight: None,
                filters: None,
            })
            .expect("fallback query should succeed")
            .len(),
        PerfCase::HybridTagFiltered => engine
            .hybrid_query(&HybridQueryRequest {
                query_text: "middleware".to_string(),
                query_embedding: vec![1.0, 0.0, 0.0, 0.0],
                version: Some("15".to_string()),
                top_k: TOP_K,
                keyword_candidate_limit: Some(CANDIDATE_LIMIT),
                vector_candidate_limit: Some(CANDIDATE_LIMIT),
                keyword_weight: None,
                vector_weight: None,
                filters: Some(HybridQueryFilters {
                    section: Some("routing".to_string()),
                    tags: vec!["auth".to_string(), "routing".to_string()],
                }),
            })
            .expect("tag-filtered query should succeed")
            .len(),
    }
}

fn measure_case(engine: &HybridEngine, dataset_size: usize, case: PerfCase) -> PerfCaseReport {
    for _ in 0..WARMUP_RUNS {
        let _ = run_case(engine, &case);
    }

    let mut durations = Vec::with_capacity(MEASURED_RUNS);
    let mut result_count = 0;
    for _ in 0..MEASURED_RUNS {
        let started_at = Instant::now();
        result_count = run_case(engine, &case);
        durations.push(started_at.elapsed().as_micros());
    }

    PerfCaseReport {
        case_name: case_name(&case).to_string(),
        query_kind: query_kind(&case).to_string(),
        doc_count: dataset_size,
        result_count,
        keyword_candidate_limit: candidate_limit(&case),
        vector_candidate_limit: candidate_limit(&case),
        top_k: top_k(&case),
        avg_micros: durations.iter().sum::<u128>() / durations.len() as u128,
        min_micros: *durations.iter().min().expect("durations should exist"),
        max_micros: *durations.iter().max().expect("durations should exist"),
    }
}

fn case_name(case: &PerfCase) -> &'static str {
    match case {
        PerfCase::SearchLimited => "search_limited",
        PerfCase::HybridKeywordHeavy => "hybrid_keyword_heavy",
        PerfCase::HybridFallback => "hybrid_fallback",
        PerfCase::HybridTagFiltered => "hybrid_tag_filtered",
    }
}

fn query_kind(case: &PerfCase) -> &'static str {
    match case {
        PerfCase::SearchLimited => "search",
        PerfCase::HybridKeywordHeavy => "hybrid_keyword_heavy",
        PerfCase::HybridFallback => "hybrid_fallback",
        PerfCase::HybridTagFiltered => "hybrid_tag_filtered",
    }
}

fn candidate_limit(case: &PerfCase) -> Option<u32> {
    match case {
        PerfCase::SearchLimited
        | PerfCase::HybridKeywordHeavy
        | PerfCase::HybridFallback
        | PerfCase::HybridTagFiltered => Some(CANDIDATE_LIMIT),
    }
}

fn top_k(case: &PerfCase) -> Option<u32> {
    match case {
        PerfCase::SearchLimited
        | PerfCase::HybridKeywordHeavy
        | PerfCase::HybridFallback
        | PerfCase::HybridTagFiltered => Some(TOP_K),
    }
}

fn write_report(report: &PerfRunReport) -> PathBuf {
    let output_dir = PathBuf::from("target/perf");
    fs::create_dir_all(&output_dir).expect("perf output directory should be created");
    let output_path = output_dir.join("performance_regression.json");
    let json = serde_json::to_string_pretty(report).expect("report should serialize");
    fs::write(&output_path, json).expect("perf report should be written");
    output_path
}

#[test]
#[ignore = "manual timing check for regression tracking"]
fn timed_performance_regression_harness() {
    let mut datasets = Vec::new();
    for dataset_size in [1_000_usize, 10_000_usize] {
        let engine = engine();
        seed_engine(&engine, dataset_size);
        datasets.push(PerfDatasetReport {
            dataset_size,
            cases: vec![
                measure_case(&engine, dataset_size, PerfCase::SearchLimited),
                measure_case(&engine, dataset_size, PerfCase::HybridKeywordHeavy),
                measure_case(&engine, dataset_size, PerfCase::HybridFallback),
                measure_case(&engine, dataset_size, PerfCase::HybridTagFiltered),
            ],
        });
    }

    let report = PerfRunReport {
        warmup_runs: WARMUP_RUNS,
        measured_runs: MEASURED_RUNS,
        generated_at_unix_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after unix epoch")
            .as_millis(),
        datasets,
    };
    let output_path = write_report(&report);

    for dataset in &report.datasets {
        for case in &dataset.cases {
            println!(
                "dataset={} {} avg={}us min={}us max={}us results={}",
                dataset.dataset_size,
                case.case_name,
                case.avg_micros,
                case.min_micros,
                case.max_micros,
                case.result_count
            );
        }
    }
    println!("saved perf report to {}", output_path.display());

    assert_eq!(report.datasets.len(), 2);
    assert!(
        report
            .datasets
            .iter()
            .all(|dataset| dataset.cases.len() == 4)
    );
    assert!(
        report
            .datasets
            .iter()
            .all(|dataset| dataset.cases.iter().all(|case| case.result_count > 0))
    );
    assert!(output_path.exists());
}
