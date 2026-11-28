-- Oturumlar. (0001'deki nota karşın hazır bir oturum kütüphanesi kullanılmıyor: kimin, hangi
-- cihazdan bağlı olduğunu görmek ve bir kullanıcının oturumlarını kapatmak için kendi tablomuz var.)
--
-- Çerezde rastgele bir anahtar durur; burada yalnızca SHA-256 özeti saklanır.
-- Veritabanını okuyabilen biri bu özetle oturum açamaz.
CREATE TABLE sessions (
    id           uuid PRIMARY KEY,
    token_hash   bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    user_id      uuid NOT NULL REFERENCES users,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),   -- uzun süre kullanılmayan oturum düşer
    expires_at   timestamptz NOT NULL,                 -- kullanılsa da bu andan sonra geçersiz
    revoked_at   timestamptz,                          -- çıkış yapıldı ya da yönetici kapattı
    ip           inet,
    user_agent   text,
    CHECK (expires_at > created_at)
);
CREATE INDEX sessions_user_idx ON sessions (user_id) WHERE revoked_at IS NULL;
