-- Zamanlanmış işlerin (kur çekme, ileride haftalık rapor) çalışma kaydı.
-- Son denemenin sonucu ekranda uyarı olarak görünür: "Kurlar 3 gündür güncellenemedi".
CREATE TABLE job_runs (
    id       bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    job      text NOT NULL,                      -- rates.fetch
    ran_at   timestamptz NOT NULL DEFAULT now(),
    ok       boolean NOT NULL,
    message  text NOT NULL                       -- "EUR ve USD kurları kaydedildi (24.11.2026)" ya da hata
);
CREATE INDEX job_runs_job_idx ON job_runs (job, id DESC);
