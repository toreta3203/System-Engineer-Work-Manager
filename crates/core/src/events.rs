use std::sync::{Arc, RwLock};

/// 코어가 플러그인에 알리는 이벤트.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 색인이 갱신됨 (바뀐 파일 수, 지워진 파일 수).
    IndexUpdated { changed: usize, removed: usize },
}

type Handler = Box<dyn Fn(&Event) + Send + Sync>;

/// 아주 단순한 동기 이벤트 버스. 구독자 오류는 다른 구독자에 영향을 주지 않는다.
#[derive(Clone, Default)]
pub struct EventBus {
    handlers: Arc<RwLock<Vec<Handler>>>,
}

impl EventBus {
    pub fn subscribe(&self, f: impl Fn(&Event) + Send + Sync + 'static) {
        self.handlers.write().unwrap().push(Box::new(f));
    }

    pub fn publish(&self, e: &Event) {
        for h in self.handlers.read().unwrap().iter() {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h(e))).is_err() {
                tracing::error!("이벤트 처리 중 오류 (무시하고 계속): {:?}", e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn panicking_handler_does_not_stop_others() {
        let bus = EventBus::default();
        let hits = Arc::new(AtomicUsize::new(0));
        bus.subscribe(|_| panic!("boom"));
        let h = hits.clone();
        bus.subscribe(move |_| {
            h.fetch_add(1, Ordering::SeqCst);
        });
        bus.publish(&Event::IndexUpdated { changed: 1, removed: 0 });
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
