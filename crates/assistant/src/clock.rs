//! The user's clock: this computer's, unless the question came from a device
//! in another time zone, as a phone's does when the server runs on UTC.

use std::future::Future;

use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveTime, TimeZone};
pub use chrono_tz::Tz;
use spark_store::now_ms;

tokio::task_local! {
    static ZONE: Tz;
}

/// Runs `work` with the clock in `zone`, or this computer's for `None`.
pub async fn within<F: Future>(zone: Option<Tz>, work: F) -> F::Output {
    match zone {
        Some(zone) => ZONE.scope(zone, work).await,
        None => work.await,
    }
}

/// `ms` on the clock.
pub fn at(ms: i64) -> Option<DateTime<FixedOffset>> {
    match ZONE.try_with(|zone| *zone) {
        Ok(zone) => zone
            .timestamp_millis_opt(ms)
            .single()
            .map(|t| t.fixed_offset()),
        Err(_) => Local
            .timestamp_millis_opt(ms)
            .single()
            .map(|t| t.fixed_offset()),
    }
}

pub fn now() -> DateTime<FixedOffset> {
    at(now_ms()).unwrap_or_else(|| Local::now().fixed_offset())
}

/// When `date` begins; `None` where the clocks skip its midnight.
pub fn midnight(date: NaiveDate) -> Option<i64> {
    let time = date.and_time(NaiveTime::MIN);
    match ZONE.try_with(|zone| *zone) {
        Ok(zone) => zone
            .from_local_datetime(&time)
            .earliest()
            .map(|t| t.timestamp_millis()),
        Err(_) => Local
            .from_local_datetime(&time)
            .earliest()
            .map(|t| t.timestamp_millis()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_phone_asks_on_its_own_clock() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let chicago = "America/Chicago".parse::<Tz>().ok();
        within(chicago, async {
            // 6 hours behind UTC in winter.
            let start = midnight(day).unwrap();
            assert_eq!(start, 1_798_610_400_000);
            assert_eq!(at(start).unwrap().to_rfc3339(), "2026-12-30T00:00:00-06:00");
        })
        .await;
        let here = Local.timestamp_millis_opt(0).single().unwrap();
        assert_eq!(at(0).unwrap(), here, "this computer's again");
    }
}
