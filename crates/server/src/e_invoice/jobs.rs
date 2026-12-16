//! Arka plan işi: sunucu çalıştığı sürece dakikada bir yarım kalan ve cevap bekleyen
//! gönderimlere bakar, saatte bir pul durumunu, 6 saatte bir gelen faturaları okur. İş sunucu
//! açılınca hemen bir kez çalışır.

use std::time::Duration;

use dirhem_api_types::EInvoiceEnvironment;

use super::{account, incoming, issue};
use crate::AppState;
use crate::error::ApiError;

/// Pul durumu bu kadar dakikada bir okunur.
const STAMP_MINUTES: u32 = 60;
/// Gelen faturalar bu kadar dakikada bir okunur (6 saat). Beklemek istemeyen kullanıcı "Gelen
/// e-Faturalar" sayfasında "Şimdi denetle"ye basar.
const INCOMING_MINUTES: u32 = 6 * 60;

/// Sunucu kapanana kadar döner; hata işi durdurmaz.
pub async fn run(state: AppState) {
    let mut minutes = tokio::time::interval(Duration::from_secs(60));
    minutes.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut count: u32 = 0;
    loop {
        minutes.tick().await;
        if let Err(error) = issue::settle_open(&state).await {
            tracing::warn!("e-Fatura gönderimleri: {error}");
        }
        if count.is_multiple_of(STAMP_MINUTES)
            && let Err(error) = hourly(&state).await
        {
            tracing::warn!("e-Fatura pul durumu: {error}");
        }
        if count.is_multiple_of(INCOMING_MINUTES)
            && let Err(error) = incoming::refresh(&state).await
        {
            tracing::warn!("gelen e-Faturalar: {error}");
        }
        // Sayaç bir gün dolunca başa döner; iki süre de günü tam böler.
        count = (count + 1) % (24 * 60);
    }
}

/// Pul durumu. Hesap kayıtlı değilse bir şey yapmaz.
pub async fn hourly(state: &AppState) -> Result<(), ApiError> {
    let environment = EInvoiceEnvironment::Production;
    let Some(account) = account::load(&mut *state.db.acquire().await?, environment).await? else {
        return Ok(());
    };
    let Some(vkn) = account.vkn.clone() else {
        return Ok(());
    };
    let session = account::session(state, environment, &account)?;
    if account.enabled {
        account::refresh_stamp(state, environment, &session, &vkn)
            .await
            .map_err(|failure| account::trouble(&failure))?;
    }
    Ok(())
}
