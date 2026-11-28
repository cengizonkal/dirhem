//! `pg_dump --format=custom` dosyasının okunması: yalnızca tablo verisi (`TABLE DATA`).
//!
//! Eski program yedeğini bu biçimde verir. Pi'deki `pg_restore` yedeği alan sürümden eski
//! olabilir; bu yüzden dosya burada, bağımsız okunur. Biçim PostgreSQL kaynağındaki
//! `pg_backup_archiver.c` ve `pg_backup_custom.c` dosyalarındaki gibidir:
//!
//! - başlık: `PGDMP`, sürüm (1.12–1.16), tamsayı ve konum boyu, biçim, sıkıştırma, tarih,
//!   veritabanı adı, sunucu ve `pg_dump` sürümü;
//! - içindekiler: her nesne için kimlik, ad, tür, şema ve `COPY` cümlesi (sütunlar);
//! - veri blokları: blok türü, nesne kimliği, parçalar (sıkıştırılmışsa tek zlib akışı).
//!
//! Satırlar `COPY` metin biçimindedir: sütunlar sekmeyle ayrılır, boş değer `\N`'dir,
//! özel karakterler ters bölüyle yazılır.

use std::collections::BTreeMap;
use std::io::Read;

use time::{Date, Month, PrimitiveDateTime, Time};

/// Okunabilen en eski ve en yeni arşiv sürümleri (PostgreSQL 10 – 18).
const MIN_VERSION: (u8, u8) = (1, 12);
const MAX_VERSION: (u8, u8) = (1, 16);

const FORMAT_CUSTOM: u8 = 1;
/// Bir tablonun açılmış verisinin üst sınırı: bozuk ya da kötü niyetli dosya belleği
/// doldurmasın. Eski programın en büyük tablosu birkaç yüz KB'dir.
const MAX_TABLE_BYTES: u64 = 256 * 1024 * 1024;
const BLOCK_DATA: u8 = 1;
const BLOCK_BLOBS: u8 = 3;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ArchiveError {
    #[error("Dosya bir PostgreSQL yedeği değil (pg_dump --format=custom bekleniyor).")]
    NotArchive,
    #[error("Yedeğin sürümü {0}.{1} okunamıyor.")]
    Version(u8, u8),
    #[error("Yedek \"custom\" biçiminde değil (pg_dump --format=custom ile alın).")]
    Format,
    #[error("Yedeğin sıkıştırma türü okunamıyor (pg_dump --compress=gzip ile alın).")]
    Compression,
    #[error("Yedek eksik ya da bozuk: {0}.")]
    Corrupt(&'static str),
    #[error("Yedeğin karakter kodlaması UTF8 değil.")]
    Encoding,
}

/// Bir tablonun verisi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub columns: Vec<String>,
    /// Her satır sütun sırasıyla; `None` boş değerdir (`NULL`).
    pub rows: Vec<Vec<Option<String>>>,
}

impl Table {
    /// Sütunun sırası.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| column == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// Yedeğin alındığı an (yedeği alan makinenin saatiyle).
    pub created_at: Option<PrimitiveDateTime>,
    pub database: String,
    /// `public` şemasındaki tablolar, adlarıyla.
    pub tables: BTreeMap<String, Table>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Compression {
    None,
    Gzip,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    int_size: usize,
    offset_size: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, ArchiveError> {
        let byte = *self
            .bytes
            .get(self.at)
            .ok_or(ArchiveError::Corrupt("dosya beklenenden kısa"))?;
        self.at += 1;
        Ok(byte)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], ArchiveError> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(ArchiveError::Corrupt("dosya beklenenden kısa"))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    /// İşaret baytı ve küçükten büyüğe `int_size` bayt.
    fn int(&mut self) -> Result<i64, ArchiveError> {
        let negative = self.byte()? != 0;
        let mut value: i64 = 0;
        for index in 0..self.int_size {
            let byte = i64::from(self.byte()?);
            if index < 8 {
                value |= byte << (index * 8);
            }
        }
        Ok(if negative { -value } else { value })
    }

    fn string(&mut self) -> Result<Option<String>, ArchiveError> {
        let length = self.int()?;
        if length < 0 {
            return Ok(None);
        }
        let length = usize::try_from(length).map_err(|_| ArchiveError::Corrupt("metin boyu"))?;
        let bytes = self.take(length)?;
        Ok(Some(String::from_utf8_lossy(bytes).into_owned()))
    }

    /// Veri bloğunun konumu: bayrak ve `offset_size` bayt. Değer kullanılmaz (bloklar sırayla
    /// okunur), yalnızca atlanır.
    fn skip_offset(&mut self) -> Result<(), ArchiveError> {
        self.byte()?;
        self.take(self.offset_size)?;
        Ok(())
    }
}

struct TocEntry {
    dump_id: i64,
    tag: String,
    desc: String,
    namespace: Option<String>,
    copy_stmt: Option<String>,
    defn: Option<String>,
}

/// Dosyayı okur.
pub fn read(bytes: &[u8]) -> Result<Archive, ArchiveError> {
    if bytes.len() < 8 || &bytes[..5] != b"PGDMP" {
        return Err(ArchiveError::NotArchive);
    }
    let mut reader = Reader {
        bytes,
        at: 5,
        int_size: 4,
        offset_size: 8,
    };
    let major = reader.byte()?;
    let minor = reader.byte()?;
    let _revision = reader.byte()?;
    let version = (major, minor);
    if version < MIN_VERSION || version > MAX_VERSION {
        return Err(ArchiveError::Version(major, minor));
    }
    reader.int_size = usize::from(reader.byte()?);
    reader.offset_size = usize::from(reader.byte()?);
    if !(1..=8).contains(&reader.int_size) || !(1..=16).contains(&reader.offset_size) {
        return Err(ArchiveError::Corrupt("tamsayı boyu"));
    }
    if reader.byte()? != FORMAT_CUSTOM {
        return Err(ArchiveError::Format);
    }
    let compression = if version >= (1, 15) {
        match reader.byte()? {
            0 => Compression::None,
            1 => Compression::Gzip,
            _ => return Err(ArchiveError::Compression),
        }
    } else {
        // Eski sürümlerde yalnızca zlib düzeyi yazılır: 0 sıkıştırmasız, gerisi zlib.
        match reader.int()? {
            0 => Compression::None,
            _ => Compression::Gzip,
        }
    };
    let mut clock = [0_i64; 7];
    for field in &mut clock {
        *field = reader.int()?;
    }
    let created_at = created_at(clock);
    let database = reader.string()?.unwrap_or_default();
    let _server_version = reader.string()?;
    let _dump_version = reader.string()?;

    let count = reader.int()?;
    if count < 0 {
        return Err(ArchiveError::Corrupt("içindekiler"));
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        entries.push(read_entry(&mut reader, version)?);
    }
    if let Some(encoding) = entries.iter().find(|entry| entry.desc == "ENCODING") {
        let defn = encoding.defn.as_deref().unwrap_or_default();
        if !defn.to_ascii_uppercase().contains("UTF8") {
            return Err(ArchiveError::Encoding);
        }
    }

    let mut tables = BTreeMap::new();
    // Veri blokları içindekilerin hemen ardından, sırayla gelir.
    while reader.at < bytes.len() {
        let block = reader.byte()?;
        let dump_id = reader.int()?;
        match block {
            BLOCK_DATA => {
                let data = read_chunks(&mut reader, compression)?;
                let Some(entry) = entries.iter().find(|entry| entry.dump_id == dump_id) else {
                    continue;
                };
                if entry.desc != "TABLE DATA" || entry.namespace.as_deref() != Some("public") {
                    continue;
                }
                let columns = entry
                    .copy_stmt
                    .as_deref()
                    .map(copy_columns)
                    .ok_or(ArchiveError::Corrupt("tablonun sütunları yok"))?;
                let rows = copy_rows(&data, columns.len())?;
                tables.insert(entry.tag.clone(), Table { columns, rows });
            }
            BLOCK_BLOBS => {
                // Büyük nesneler: kimlik, parçalar; kimlik 0 bitirir.
                while reader.int()? != 0 {
                    read_chunks(&mut reader, compression)?;
                }
            }
            _ => return Err(ArchiveError::Corrupt("tanınmayan veri bloğu")),
        }
    }
    Ok(Archive {
        created_at,
        database,
        tables,
    })
}

fn read_entry(reader: &mut Reader<'_>, version: (u8, u8)) -> Result<TocEntry, ArchiveError> {
    let dump_id = reader.int()?;
    let _had_dumper = reader.int()?;
    let _table_oid = reader.string()?;
    let _oid = reader.string()?;
    let tag = reader.string()?.unwrap_or_default();
    let desc = reader.string()?.unwrap_or_default();
    let _section = reader.int()?;
    let defn = reader.string()?;
    let _drop = reader.string()?;
    let copy_stmt = reader.string()?;
    let namespace = reader.string()?;
    let _tablespace = reader.string()?;
    if version >= (1, 14) {
        let _table_am = reader.string()?;
    }
    if version >= (1, 16) {
        let _relkind = reader.int()?;
    }
    let _owner = reader.string()?;
    let _with_oids = reader.string()?;
    // Bağımlılıklar: boş değere kadar.
    while reader.string()?.is_some() {}
    reader.skip_offset()?;
    Ok(TocEntry {
        dump_id,
        tag,
        desc,
        namespace,
        copy_stmt,
        defn,
    })
}

/// Veri parçaları: boy, bayt; boy 0 bitirir. Sıkıştırılmışsa parçalar tek bir zlib akışıdır.
fn read_chunks(reader: &mut Reader<'_>, compression: Compression) -> Result<Vec<u8>, ArchiveError> {
    let mut raw = Vec::new();
    loop {
        let length = reader.int()?;
        if length == 0 {
            break;
        }
        let length = usize::try_from(length).map_err(|_| ArchiveError::Corrupt("parça boyu"))?;
        raw.extend_from_slice(reader.take(length)?);
    }
    match compression {
        Compression::None => Ok(raw),
        Compression::Gzip => {
            if raw.is_empty() {
                return Ok(raw);
            }
            let mut data = Vec::new();
            flate2::read::ZlibDecoder::new(raw.as_slice())
                .take(MAX_TABLE_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(|_| ArchiveError::Corrupt("sıkıştırılmış veri açılamadı"))?;
            if data.len() as u64 > MAX_TABLE_BYTES {
                return Err(ArchiveError::Corrupt("bir tablonun verisi çok büyük"));
            }
            Ok(data)
        }
    }
}

/// `tm` alanları: saniye, dakika, saat, gün, ay (0'dan), yıl (1900'den), yaz saati.
fn created_at(clock: [i64; 7]) -> Option<PrimitiveDateTime> {
    let [second, minute, hour, day, month, year, _] = clock;
    let month = Month::try_from(u8::try_from(month + 1).ok()?).ok()?;
    let date = Date::from_calendar_date(
        i32::try_from(year + 1900).ok()?,
        month,
        u8::try_from(day).ok()?,
    )
    .ok()?;
    let time = Time::from_hms(
        u8::try_from(hour).ok()?,
        u8::try_from(minute).ok()?,
        u8::try_from(second).ok()?,
    )
    .ok()?;
    Some(PrimitiveDateTime::new(date, time))
}

/// `COPY public.t (a, "b c", d) FROM stdin;` → `["a", "b c", "d"]`.
fn copy_columns(statement: &str) -> Vec<String> {
    let Some(open) = statement.find('(') else {
        return Vec::new();
    };
    let Some(close) = statement.rfind(") FROM") else {
        return Vec::new();
    };
    let inner = &statement[open + 1..close];
    let mut columns = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                current.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => columns.push(std::mem::take(&mut current).trim().to_owned()),
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        columns.push(current.trim().to_owned());
    }
    columns
}

/// `COPY` metin biçimindeki satırlar.
fn copy_rows(data: &[u8], width: usize) -> Result<Vec<Vec<Option<String>>>, ArchiveError> {
    let mut rows = Vec::new();
    for line in data.split(|byte| *byte == b'\n') {
        if line.is_empty() || line == b"\\." {
            continue;
        }
        let fields: Vec<Option<String>> = line
            .split(|byte| *byte == b'\t')
            .map(copy_field)
            .collect::<Result<_, _>>()?;
        if fields.len() != width {
            return Err(ArchiveError::Corrupt("satırdaki sütun sayısı tutmuyor"));
        }
        rows.push(fields);
    }
    Ok(rows)
}

fn copy_field(field: &[u8]) -> Result<Option<String>, ArchiveError> {
    if field == b"\\N" {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(field.len());
    let mut index = 0;
    while index < field.len() {
        let byte = field[index];
        index += 1;
        if byte != b'\\' || index == field.len() {
            out.push(byte);
            continue;
        }
        let next = field[index];
        index += 1;
        match next {
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0b),
            b'0'..=b'7' => {
                let mut value = u32::from(next - b'0');
                for _ in 0..2 {
                    match field.get(index) {
                        Some(digit @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(digit - b'0');
                            index += 1;
                        }
                        _ => break,
                    }
                }
                out.push((value & 0xff) as u8);
            }
            b'x' => {
                let mut value = 0_u32;
                let mut digits = 0;
                while digits < 2 {
                    match field.get(index).and_then(|d| char::from(*d).to_digit(16)) {
                        Some(digit) => {
                            value = value * 16 + digit;
                            index += 1;
                            digits += 1;
                        }
                        None => break,
                    }
                }
                if digits == 0 {
                    out.push(b'x');
                } else {
                    out.push((value & 0xff) as u8);
                }
            }
            other => out.push(other),
        }
    }
    String::from_utf8(out)
        .map(Some)
        .map_err(|_| ArchiveError::Corrupt("metin UTF8 değil"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_of_copy_statement() {
        assert_eq!(
            copy_columns("COPY public.urunler (id, stok_kodu, \"ad \"\"x\"\"\") FROM stdin;\n"),
            vec!["id", "stok_kodu", "ad \"x\""]
        );
    }

    #[test]
    fn copy_text_escapes() {
        assert_eq!(copy_field(b"\\N").unwrap(), None);
        assert_eq!(
            copy_field(b"a\\tb\\nc\\\\d").unwrap().unwrap(),
            "a\tb\nc\\d"
        );
        assert_eq!(copy_field(b"\\101\\x42").unwrap().unwrap(), "AB");
        assert_eq!(copy_field("Ş".as_bytes()).unwrap().unwrap(), "Ş");
        assert_eq!(copy_field(b"").unwrap().unwrap(), "");
    }

    #[test]
    fn rows_must_match_columns() {
        let rows = copy_rows(b"1\tx\n2\t\\N\n", 2).unwrap();
        assert_eq!(rows[1], vec![Some("2".to_owned()), None]);
        assert!(copy_rows(b"1\tx\ty\n", 2).is_err());
    }

    #[test]
    fn rejects_other_files() {
        assert_eq!(read(b"PK\x03\x04 zip"), Err(ArchiveError::NotArchive));
        assert_eq!(
            read(b"PGDMP\x01\x05\x00\x04\x08\x01"),
            Err(ArchiveError::Version(1, 5))
        );
        assert!(matches!(
            read(b"PGDMP\x01\x10\x00\x04\x08\x01\x01"),
            Err(ArchiveError::Corrupt(_))
        ));
    }
}
