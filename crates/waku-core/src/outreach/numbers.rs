//! Whether the product answers, and what it earned.
use std::time::Instant;

use serde_json::Value;

use super::*;

const MONTH: u64 = 30 * 24 * 60 * 60;
const PAGES: usize = 30;

/// Open the product's address the way a browser would.
pub(super) fn site(address: &str, before: Option<&SiteStatus>, now: u64) -> Result<SiteStatus> {
    let started = Instant::now();
    let answer = client()?.get(address).send();
    let millis = started.elapsed().as_millis() as u64;
    let detail = match &answer {
        Ok(answer) if answer.status().is_success() => None,
        Ok(answer) => Some(format!(
            "it answers with error {}",
            answer.status().as_u16()
        )),
        Err(error) if error.is_timeout() => Some("it does not answer in time".into()),
        Err(_) => Some("it cannot be reached".into()),
    };
    Ok(status(detail, millis, before, now))
}
fn status(
    detail: Option<String>,
    millis: u64,
    before: Option<&SiteStatus>,
    now: u64,
) -> SiteStatus {
    let up = detail.is_none();
    SiteStatus {
        up,
        millis,
        checked_at: now,
        since: before
            .filter(|before| before.up == up)
            .map_or(now, |before| before.since),
        detail,
    }
}

/// Payments of the last 60 days from Stripe, read with a key that can do
/// nothing else.
pub(super) fn revenue(key: &str, now: u64) -> Result<Revenue> {
    ensure!(
        key.starts_with("rk_"),
        "Use a restricted key (it starts with rk_) that may only read the balance. Ion does not accept a key that can move money"
    );
    let client = client()?;
    let mut rows: Vec<Value> = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..PAGES {
        let from = (now - 2 * MONTH).to_string();
        let mut request = client
            .get("https://api.stripe.com/v1/balance_transactions")
            .query(&[("limit", "100"), ("created[gte]", from.as_str())])
            .bearer_auth(key);
        if let Some(after) = &after {
            request = request.query(&[("starting_after", after)]);
        }
        let mut page = json(reached(request.send(), "Stripe")?, "Stripe")?;
        let more = page["has_more"] == true;
        let Value::Array(found) = page["data"].take() else {
            bail!("Stripe sent an answer Ion cannot read");
        };
        after = found
            .last()
            .and_then(|row| row["id"].as_str().map(str::to_owned));
        rows.extend(found);
        if !more || after.is_none() {
            break;
        }
    }
    Ok(sum(&rows, now))
}
/// Payments less refunds, in the currency most of them arrive in.
fn sum(rows: &[Value], now: u64) -> Revenue {
    let earned = |row: &&Value| {
        matches!(
            row["type"].as_str(),
            Some("charge" | "payment" | "refund" | "payment_refund" | "payment_failure_refund")
        )
    };
    let mut currencies: HashMap<&str, usize> = HashMap::new();
    for row in rows.iter().filter(earned) {
        *currencies
            .entry(row["currency"].as_str().unwrap_or("usd"))
            .or_default() += 1;
    }
    let currency = currencies
        .into_iter()
        .max_by_key(|(name, count)| (*count, std::cmp::Reverse(*name)))
        .map_or("usd", |(name, _)| name)
        .to_owned();
    let mut revenue = Revenue {
        currency,
        last: 0,
        before: 0,
        payments: 0,
        as_of: now,
    };
    for row in rows.iter().filter(earned) {
        if row["currency"].as_str() != Some(&revenue.currency) {
            continue;
        }
        let amount = row["amount"].as_i64().unwrap_or(0);
        if row["created"].as_u64().unwrap_or(0) >= now - MONTH {
            revenue.last += amount;
            revenue.payments += u32::from(amount > 0);
        } else {
            revenue.before += amount;
        }
    }
    revenue
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn revenue_counts_payments_and_refunds_but_not_payouts() {
        let now = 100 * MONTH;
        let row = |kind: &str, amount: i64, currency: &str, days: u64| json!({"type":kind,"amount":amount,"currency":currency,"created":now - days * 86_400});
        let revenue = sum(
            &[
                row("charge", 2_000, "eur", 1),
                row("charge", 1_000, "eur", 40),
                row("refund", -500, "eur", 2),
                row("payout", -9_000, "eur", 2),
                row("charge", 7_000, "usd", 3),
            ],
            now,
        );
        assert_eq!((revenue.currency.as_str(), revenue.payments), ("eur", 1));
        assert_eq!((revenue.last, revenue.before), (1_500, 1_000));
        assert_eq!(money(revenue.last, "eur"), "15.00 EUR");
        assert_eq!(money(1_500, "jpy"), "1500 JPY");
        assert_eq!(sum(&[], now).last, 0);
    }

    #[test]
    fn a_key_that_can_move_money_is_refused_before_it_is_used() {
        let error = revenue("sk_live_abc", 10 * MONTH).unwrap_err().to_string();
        assert!(error.contains("restricted") && !error.contains("sk_live_abc"));
    }

    #[test]
    fn an_outage_keeps_the_time_it_began() {
        let down = status(Some("it cannot be reached".into()), 5, None, 100);
        let still = status(
            Some("it does not answer in time".into()),
            5,
            Some(&down),
            200,
        );
        assert_eq!((still.up, still.since, still.checked_at), (false, 100, 200));
        let back = status(None, 40, Some(&still), 300);
        assert_eq!((back.up, back.since), (true, 300));
    }
}
