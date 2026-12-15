use std::io::{BufRead, IsTerminal};
use std::process::ExitCode;

use dirhem_server::config::Config;
use dirhem_server::migrations::{self, MIGRATOR};
use dirhem_server::{AppState, admin, app, app_with_web, e_invoice, rates, weekly};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

const USAGE: &str = "kullanım: dirhem-server [komut]
  serve                                    API sunucusunu başlatır (varsayılan)
  migrate                                  bekleyen veritabanı göçlerini uygular
  create-admin <kullanıcı adı> [görünen ad]  yönetici kullanıcısı oluşturur; parolayı sorar
  fetch-rates [YYYY-AA-GG]                 KKTC Merkez Bankası kurlarını çeker (tarih yoksa bugün ve yarın)
  weekly-report [YYYY-AA-GG]               haftalık özeti hazırlar (tarih yoksa bu hafta)
  check-totals [\"YYYY-AA-GG SS:DD:ss\"]      mizan, cari ve parti bakiyelerinin özeti (geri yükleme
                                           testi); zaman verilirse o ana kadar yazılan kayıtlar";

type AnyError = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() -> ExitCode {
    dotenvy::dotenv().ok();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map_or("serve", String::as_str);
    if command == "check-totals" {
        // Özet stdout'tadır ve iki veritabanında karşılaştırılır: araya günlük satırı girmesin.
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .init();
    } else {
        tracing_subscriber::fmt::init();
    }
    let known = matches!(command, "serve" | "migrate")
        || (command == "create-admin" && (2..=3).contains(&args.len()))
        || (command == "fetch-rates" && args.len() <= 2)
        || (command == "weekly-report" && args.len() <= 2)
        || (command == "check-totals" && args.len() <= 2);
    if !known {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }

    match run(command, &args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: &str, args: &[String]) -> Result<(), AnyError> {
    let config = Config::from_env()?;
    let db = PgPoolOptions::new()
        .max_connections(5)
        .connect(&config.database_url)
        .await?;

    match command {
        "migrate" => {
            MIGRATOR.run(&db).await?;
            tracing::info!("veritabanı güncel");
            Ok(())
        }
        "fetch-rates" => {
            let date = match args.get(1) {
                Some(text) => Some(
                    dirhem_server::input::parse_iso_date(text)
                        .ok_or("tarih YYYY-AA-GG biçiminde olmalı")?,
                ),
                None => None,
            };
            // Başarısız deneme de job_runs'a yazılır; çıkış kodu systemd'nin görmesi içindir.
            let message = rates::fetch_and_store(&db, &rates::KktcMerkezBankasi, date).await?;
            tracing::info!("{message}");
            Ok(())
        }
        "weekly-report" => {
            let date = match args.get(1) {
                Some(text) => Some(
                    dirhem_server::input::parse_iso_date(text)
                        .ok_or("tarih YYYY-AA-GG biçiminde olmalı")?,
                ),
                None => None,
            };
            // Sonuç job_runs'a da yazılır; çıkış kodu systemd'nin görmesi içindir.
            let message = weekly::run_job(&db, date, config.backup_dir.as_deref()).await?;
            tracing::info!("{message}");
            Ok(())
        }
        "check-totals" => {
            let cutoff = match args.get(1) {
                Some(text) => Some(
                    dirhem_server::restore_check::parse_cutoff(text)
                        .ok_or("zaman \"YYYY-AA-GG SS:DD:ss\" biçiminde olmalı")?,
                ),
                None => None,
            };
            print!(
                "{}",
                dirhem_server::restore_check::summary(&db, cutoff).await?
            );
            Ok(())
        }
        "create-admin" => {
            let username = &args[1];
            let display_name = args.get(2).unwrap_or(username);
            let password = read_new_password()?;
            admin::create_admin(&db, username, display_name, &password).await?;
            println!("yönetici oluşturuldu: {username}");
            Ok(())
        }
        _ => serve(config, db).await,
    }
}

/// Parolayı terminalden ekrana yazdırmadan iki kez sorar.
/// Girdi terminal değilse (betik, boru) tek satır okur.
fn read_new_password() -> Result<String, AnyError> {
    if !std::io::stdin().is_terminal() {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        return Ok(line.trim_end_matches(['\r', '\n']).to_owned());
    }
    let password = rpassword::prompt_password("Parola: ")?;
    let again = rpassword::prompt_password("Parola (tekrar): ")?;
    if password != again {
        return Err("parolalar aynı değil".into());
    }
    Ok(password)
}

async fn serve(config: Config, db: PgPool) -> Result<(), AnyError> {
    let pending = migrations::pending(&db).await?;
    if !pending.is_empty() {
        return Err(format!(
            "veritabanında {} bekleyen göç var ({pending:?}); önce `dirhem-server migrate` çalıştırın",
            pending.len()
        )
        .into());
    }

    let state = AppState::new(db)
        .with_environment(config.environment)
        .with_files_dir(config.files_dir.clone())
        .with_backup_dir(config.backup_dir.clone())
        .with_database_url(Some(config.database_url.clone()))
        .with_release(dirhem_server::update::running_release())
        .with_update(config.update.clone())
        .with_secret_dir(config.secret_dir.clone())
        .with_e_invoice(e_invoice::EInvoice::new(
            std::sync::Arc::new(e_invoice::client::Curl),
            config.e_invoice_url.clone(),
        ));
    if let Some(url) = &config.e_invoice_url {
        tracing::warn!("DIRHEM_E_INVOICE_URL: e-Fatura Maliye'ye değil {url} adresine gider");
    }
    tokio::spawn(e_invoice::jobs::run(state.clone()));
    let router = match &config.web_dir {
        Some(dir) => {
            if !dir.join("index.html").is_file() {
                return Err(
                    format!("DIRHEM_WEB_DIR içinde index.html yok: {}", dir.display()).into(),
                );
            }
            tracing::info!("arayüz sunuluyor: {}", dir.display());
            app_with_web(state, dir)
        }
        None => {
            tracing::warn!("DIRHEM_WEB_DIR tanımlı değil: yalnızca API sunuluyor");
            app(state)
        }
    };

    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!("dinleniyor: http://{}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!("kapatma sinyali dinlenemedi: {error}");
    }
    tracing::info!("kapatılıyor");
}
