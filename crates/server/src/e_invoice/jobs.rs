//! Arka plan işi: sunucu çalıştığı sürece dakikada bir yarım kalan ve cevap bekleyen
//! gönderimlere bakar, saatte bir pul durumunu ve gelen faturaları okur.

use std::time::Duration;

use dirhem_api_types::EInvoiceEnvironment;

use super::{account, incoming, issue};
use crate::AppState;
use crate::error::ApiError;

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
        if count.is_multiple_of(60) {
            if let Err(error) = hourly(&state).await {
                tracing::warn!("e-Fatura pul durumu: {error}");
            }
            if let Err(error) = incoming::refresh(&state).await {
                tracing::warn!("gelen e-Faturalar: {error}");
            }
        }
        count = count.wrapping_add(1);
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
