use std::future::Future;
use tokio::sync::watch;

pub(crate) const CANCELLED: &str = "ダウンロードをキャンセルしました。";

pub(crate) struct Cancellation(pub(crate) watch::Receiver<bool>);

impl Cancellation {
    pub(crate) fn check(&self) -> Result<(), String> {
        if *self.0.borrow() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }

    pub(crate) async fn during<T>(
        &mut self,
        operation: impl Future<Output = T>,
    ) -> Result<T, String> {
        self.check()?;
        tokio::select! {
            biased;
            _ = self.0.wait_for(|cancelled| *cancelled) => Err(CANCELLED.into()),
            result = operation => Ok(result),
        }
    }
}
