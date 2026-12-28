use ehviewer_windows11_lib::{
    client::err::EhResult,
    download::queen::{ImageFetcher, QueenResult, SpiderQueen},
};
use std::{
    future::Future,
    pin::Pin,
    sync::{atomic::AtomicBool, Arc},
    time::{Duration, Instant},
};
type Task<'a, T> = Pin<Box<dyn Future<Output = EhResult<T>> + Send + 'a>>;
struct Local;
impl ImageFetcher for Local {
    fn resolve(&self, i: u32) -> Task<'_, String> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            Ok(i.to_string())
        })
    }
    fn fetch(&self, _: u32, _: String, _: Duration) -> Task<'_, Vec<u8>> {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let mut data = vec![0; 262144];
            data[..3].copy_from_slice(&[255, 216, 255]);
            Ok(data)
        })
    }
}
#[tokio::test]
#[ignore = "manual offline throughput comparison"]
async fn timing() {
    for n in 0..5 {
        let dir = std::env::temp_dir().join(format!("ehv-timing-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let q = SpiderQueen::new(
            100,
            5,
            Duration::from_secs(3),
            0,
            dir.clone(),
            Arc::new(Local),
            Arc::new(AtomicBool::new(false)),
        )
        .with_lookahead(true);
        let start = Instant::now();
        assert_eq!(q.run().await, QueenResult::Done { complete: 100 });
        println!("timing {} ms", start.elapsed().as_millis());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
