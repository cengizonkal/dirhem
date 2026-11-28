//! Mevcut programdan geçiş aracı (PLAN.md 9, Faz 2 bölüm 3.12).
//!
//! ```text
//! dirhem-migrate-legacy report <dizin>
//! dirhem-migrate-legacy import <dizin> --as <kullanıcı adı> [--apply]
//! ```
//!
//! `<dizin>`, mevcut programın dört dışa aktarımının (Musteriler_*, Stok_Listesi_*,
//! Satislar_*, Stok_Hareketleri_*.xlsx) durduğu dizindir. `import` varsayılan olarak hiçbir
//! şey yazmaz, ne yazacağını söyler; `--apply` ile tek transaction'da yazar.

mod import;
mod records;
mod report;
#[cfg(test)]
mod scenarios;
mod sheet;
mod text;

use std::path::PathBuf;
use std::process::ExitCode;

use sqlx::postgres::PgPoolOptions;

const USAGE: &str = "kullanım:
  dirhem-migrate-legacy report <dizin>                               sorunlu satırları ve özeti yazar
  dirhem-migrate-legacy import <dizin> --as <kullanıcı adı> [--apply]  aktarır (--apply olmadan yalnızca ne yazacağını söyler)";

type AnyError = Box<dyn std::error::Error>;

enum Command {
    Report(PathBuf),
    Import {
        dir: PathBuf,
        username: String,
        apply: bool,
    },
}

fn parse(args: &[String]) -> Option<Command> {
    match args {
        [command, dir] if command == "report" => Some(Command::Report(dir.into())),
        [command, dir, rest @ ..] if command == "import" => {
            let mut username = None;
            let mut apply = false;
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                match arg.as_str() {
                    "--as" => username = Some(rest.next()?.clone()),
                    "--apply" => apply = true,
                    _ => return None,
                }
            }
            Some(Command::Import {
                dir: dir.into(),
                username: username?,
                apply,
            })
        }
        _ => None,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    dotenvy::dotenv().ok();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = parse(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hata: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command) -> Result<(), AnyError> {
    match command {
        Command::Report(dir) => {
            let legacy = records::load(&dir)?;
            let issues = report::analyse(&legacy);
            print!("{}", report::render(&legacy, &issues));
            Ok(())
        }
        Command::Import {
            dir,
            username,
            apply,
        } => {
            let legacy = records::load(&dir)?;
            let url = std::env::var("DATABASE_URL")
                .map_err(|_| "DATABASE_URL tanımlı değil (.env ya da ortam değişkeni)")?;
            let db = PgPoolOptions::new()
                .max_connections(1)
                .connect(&url)
                .await?;
            let mut tx = db.begin().await?;
            let user_id = import::find_user(&mut tx, &username)
                .await?
                .ok_or_else(|| format!("\"{username}\" adında etkin kullanıcı yok"))?;
            let existing = import::load_existing(&mut tx).await?;
            let mut plan = import::plan(&legacy, &existing);
            // Okuma sırasında atlanan satırlar da günlüğe girer.
            plan.log.splice(
                0..0,
                legacy.issues.iter().map(|issue| import::LogEntry {
                    file: issue.file.clone(),
                    row: issue.row,
                    severity: issue.severity,
                    message: format!("{}: {}", issue.category, issue.message),
                }),
            );
            print!("{}", import::summary(&plan));
            if apply {
                import::apply(&mut tx, &plan, user_id).await?;
                tx.commit().await?;
                println!("Yazıldı.");
            } else {
                tx.rollback().await?;
                println!("Kuru çalıştırma: hiçbir şey yazılmadı. Yazmak için --apply ekleyin.");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn command_line() {
        assert!(matches!(
            parse(&args("report belgeler")),
            Some(Command::Report(_))
        ));
        assert!(matches!(
            parse(&args("import belgeler --as ali --apply")),
            Some(Command::Import { apply: true, .. })
        ));
        assert!(matches!(
            parse(&args("import belgeler --as ali")),
            Some(Command::Import { apply: false, .. })
        ));
        assert!(parse(&args("import belgeler")).is_none(), "--as zorunlu");
        assert!(parse(&args("import belgeler --as")).is_none());
        assert!(parse(&args("sil belgeler")).is_none());
    }
}
