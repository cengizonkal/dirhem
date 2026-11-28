//! Geri yükleme testi (PLAN.md 8.4): `dirhem-server check-totals [zaman]`.
//!
//! Veritabanının karşılaştırılabilir düz metin özeti: fiş sayıları, mizan toplamları, hesap
//! bakiyeleri, cari bakiyeleri (para birimi bazında) ve parti (stok) bakiyeleri. Aylık geri
//! yükleme testi (`deploy/pi/dirhem-geri-yukleme-testi`) son gece yedeğini geçici bir
//! veritabanına açar, özeti hem orada hem canlıda alır ve iki metni karşılaştırır.
//!
//! Canlıda yedekten sonra kayıt girilmiş olabilir. Bu yüzden özet bir kesim anıyla alınabilir:
//! yalnızca o andan önce yazılmış fişler ve stok hareketleri sayılır (`created_at`). Kesim
//! firmanın saat dilimindedir (yedek dosyasının adındaki saat). Satırlar kimlik ve kodla
//! sıralıdır; ad gibi sonradan değişebilen alanlar yazılmaz.

use rust_decimal::Decimal;
use sqlx::PgPool;
use time::{Date, PrimitiveDateTime, Time};

/// Firmanın saat dilimi (SQL ifadesi).
const TZ: &str = "coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia')";

/// "2026-11-24 02:30:00" ya da "2026-11-24T02:30" → zaman.
pub fn parse_cutoff(text: &str) -> Option<PrimitiveDateTime> {
    let text = text.trim();
    let (date, time) = text.split_once([' ', 'T'])?;
    let date: Date = crate::input::parse_iso_date(date)?;
    let mut parts = time.split(':');
    let hour = parts.next()?.parse().ok()?;
    let minute = parts.next()?.parse().ok()?;
    let second = match parts.next() {
        Some(s) => s.parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(PrimitiveDateTime::new(
        date,
        Time::from_hms(hour, minute, second).ok()?,
    ))
}

/// "2026-11-24 02:30:00".
fn stamp(at: PrimitiveDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second()
    )
}

/// Özetin metni. `cutoff` verilirse yalnızca o andan (firmanın saat diliminde) önce yazılmış
/// fişler ve stok hareketleri sayılır.
pub async fn summary(
    db: &PgPool,
    cutoff: Option<PrimitiveDateTime>,
) -> Result<String, sqlx::Error> {
    // Kesim yoksa her şey: uzak bir gelecek.
    let until = cutoff.unwrap_or(PrimitiveDateTime::new(
        Date::from_calendar_date(9999, time::Month::December, 31).unwrap_or(Date::MAX),
        Time::MIDNIGHT,
    ));
    let mut out = String::new();
    let mut line = |text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    line("dirhem denetim özeti".to_owned());
    line(match cutoff {
        Some(at) => format!("kesim: {}", stamp(at)),
        None => "kesim: yok (bütün kayıtlar)".to_owned(),
    });

    let entries = format!(
        "SELECT e.* FROM journal_entries e
          WHERE e.created_at <= ($1::timestamp AT TIME ZONE {TZ})"
    );
    let (entry_count, line_count, debit, credit, unbalanced): (i64, i64, Decimal, Decimal, i64) =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "WITH e AS ({entries}),
                  l AS (SELECT l.* FROM journal_lines l JOIN e ON e.id = l.entry_id)
             SELECT (SELECT count(*) FROM e), (SELECT count(*) FROM l),
                    coalesce((SELECT sum(debit_try) FROM l), 0),
                    coalesce((SELECT sum(credit_try) FROM l), 0),
                    (SELECT count(*) FROM (SELECT entry_id FROM l GROUP BY entry_id
                                            HAVING sum(debit_try) <> sum(credit_try)) x)"
        )))
        .bind(until)
        .fetch_one(db)
        .await?;
    line(format!("fiş: {entry_count} · satır: {line_count}"));
    line(format!(
        "mizan: borç {debit:.2} · alacak {credit:.2} · fark {:.2} · dengesiz fiş {unbalanced}",
        debit - credit
    ));

    let accounts: Vec<(String, Decimal, Decimal)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH e AS ({entries})
         SELECT a.code, sum(l.debit_try), sum(l.credit_try)
           FROM journal_lines l JOIN e ON e.id = l.entry_id JOIN accounts a ON a.id = l.account_id
          GROUP BY a.code ORDER BY a.code"
    )))
    .bind(until)
    .fetch_all(db)
    .await?;
    for (code, debit, credit) in accounts {
        line(format!(
            "hesap {code} borç {debit:.2} alacak {credit:.2} bakiye {:.2}",
            debit - credit
        ));
    }

    let parties: Vec<(uuid::Uuid, String, String, Decimal, Decimal)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "WITH e AS ({entries})
             SELECT l.party_id, a.code, l.currency,
                    sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END),
                    sum(l.debit_try - l.credit_try)
               FROM journal_lines l JOIN e ON e.id = l.entry_id
               JOIN accounts a ON a.id = l.account_id
              WHERE l.party_id IS NOT NULL
              GROUP BY 1, 2, 3
             HAVING sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END) <> 0
                 OR sum(l.debit_try - l.credit_try) <> 0
              ORDER BY 1, 2, 3"
        )))
        .bind(until)
        .fetch_all(db)
        .await?;
    line(format!("cari bakiyesi: {}", parties.len()));
    for (party, code, currency, balance, balance_try) in parties {
        line(format!(
            "cari {party} {code} {currency} {balance:.2} · TL {balance_try:.2}"
        ));
    }

    let lots: Vec<(uuid::Uuid, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT lot_id, sum(quantity)::bigint FROM stock_movements
          WHERE created_at <= ($1::timestamp AT TIME ZONE {TZ})
          GROUP BY lot_id HAVING sum(quantity) <> 0 ORDER BY lot_id"
    )))
    .bind(until)
    .fetch_all(db)
    .await?;
    let units: i64 = lots.iter().map(|(_, q)| q).sum();
    line(format!("parti: {} · adet: {units}", lots.len()));
    for (lot, quantity) in lots {
        line(format!("parti {lot} {quantity}"));
    }

    // Parti tablosu hareketlerin toplamına eşit mi (kesimden bağımsız: tablonun bugünkü hali).
    let drifted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM lot_balances b
           LEFT JOIN (SELECT lot_id, sum(quantity) AS q FROM stock_movements GROUP BY lot_id) m
                  ON m.lot_id = b.lot_id
          WHERE b.quantity <> coalesce(m.q, 0)",
    )
    .fetch_one(db)
    .await?;
    line(if drifted == 0 {
        "parti tablosu: hareketlerle tutarlı".to_owned()
    } else {
        format!("parti tablosu: {drifted} parti hareketlerle TUTMUYOR")
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoffs_parse_with_space_or_t() {
        let at = parse_cutoff("2026-11-24 02:30:05").unwrap();
        assert_eq!(stamp(at), "2026-11-24 02:30:05");
        assert_eq!(
            parse_cutoff("2026-11-24T02:30"),
            Some(at.replace_second(0).unwrap())
        );
        assert_eq!(parse_cutoff("2026-11-24"), None);
        assert_eq!(parse_cutoff("2026-11-24 25:00"), None);
        assert_eq!(parse_cutoff("2026-11-24 02:30:00:00"), None);
    }
}
