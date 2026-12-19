use super::*;
use std::fmt::Write;

pub(super) fn hex(bytes: [u8; 32]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub(super) fn lock<'a>(
    pg: &mut impl Session,
    from: Fence<'a>,
    next: Fence<'a>,
) -> Result<(Fence<'a>, bool, String)> {
    pg.send("BEGIN; SET LOCAL ROLE daedalus_deploy_transfer; SET LOCAL TIME ZONE 'UTC'; SET LOCAL extra_float_digits=1;
 SET LOCAL lock_timeout='5s'; SET LOCAL statement_timeout='30s';
 SELECT executor||':'||generation||':'||paused||':'||coalesce(checkpoint,'') FROM public.deploy_owner WHERE singleton FOR UPDATE;")?;
    let line = pg.line()?;
    let mut parts = line.split(':');
    let (w, g, p, c) = (parts.next(), parts.next(), parts.next(), parts.next());
    let f = [from, next]
        .into_iter()
        .find(|f| {
            w == Some(name(f.executor))
                && g.and_then(|s| s.parse::<i64>().ok()) == Some(f.generation)
        })
        .context("stale PostgreSQL generation")?;
    let paused = p.context("missing pause")?.parse()?;
    pg.send("SELECT NOT EXISTS(SELECT 1 FROM public.deploy_activity) AND NOT EXISTS(SELECT 1 FROM public.builds WHERE state NOT IN ('succeeded','cancelled','superseded','failed'));")?;
    ensure!(pg.line()? == "t", "PostgreSQL not idle");
    Ok((f, paused, c.context("missing checkpoint")?.into()))
}

fn relation(t: Table) -> String {
    if t == Table::Settings {
        "deploy_history.transfer_settings".into()
    } else {
        format!("public.{}", t.name())
    }
}
fn collect(pg: &mut impl Session, sql: &str) -> Result<Vec<String>> {
    pg.send(&format!("{sql}; SELECT 'end';"))?;
    let mut v = vec![];
    loop {
        let s = pg.line()?;
        if s == "end" {
            return Ok(v);
        }
        ensure!(
            s.len() <= 8 * 1024 * 1024 && s.starts_with('{'),
            "invalid history row"
        );
        v.push(s);
    }
}
pub(super) fn read(pg: &mut impl Session) -> Result<(Checkpoint, Rows)> {
    pg.send("SELECT deploy_history.current();")?;
    let head = pg.line()?;
    let (epoch, pos) = head.split_once(':').context("missing history head")?;
    ensure!(epoch.len() == 32, "invalid epoch");
    let at = Checkpoint {
        epoch: u128::from_str_radix(epoch, 16)?.to_be_bytes(),
        position: pos.parse()?,
    };
    let mut rows = Rows::default();
    for (t, out) in Table::ALL.into_iter().zip(&mut rows) {
        *out = collect(
            pg,
            &format!("SELECT to_jsonb(t)::text FROM {} t", relation(t)),
        )?;
    }
    Ok((at, rows))
}

/// `public.builds.id` is a uuid: a ledger row with any other id (build.now
/// minted 16-hex ids until 6.8.4) would fail the cast inside the staging
/// session. Refuse before anything is sent, in words with no row content.
pub(super) fn uuid_builds(images: &Rows) -> Result<()> {
    let mut bad = 0usize;
    for raw in &images[Table::Builds as usize] {
        let image: Value = serde_json::from_str(raw)?;
        let id = image.get("id").and_then(Value::as_str).unwrap_or("");
        if !projection::Copy::valid_build_id(id) {
            bad += 1;
        }
    }
    ensure!(
        bad == 0,
        "{bad} ledger build id(s) are not UUIDs; PostgreSQL's builds.id cannot take them"
    );
    Ok(())
}

/// Only static table names enter SQL. PostgreSQL COPY consumes the JSON
/// on stdin. Escape backslashes so even a line-break escape is literal.
pub(super) fn canonical(pg: &mut impl Session, images: &Rows) -> Result<Rows> {
    uuid_builds(images)?;
    let mut result = Rows::default();
    for ((t, input), out) in Table::ALL.into_iter().zip(images).zip(&mut result) {
        let n = t.name();
        let rel = relation(t);
        let id = if t == Table::Settings { "key" } else { "id" };
        pg.send(&format!("CREATE TEMP TABLE input_{n}(body jsonb NOT NULL) ON COMMIT DROP; COPY pg_temp.input_{n} FROM STDIN;"))?;
        for image in input {
            ensure!(
                image.starts_with('{')
                    && !image.contains(['\r', '\n', '\t'])
                    && image.len() <= 8 * 1024 * 1024,
                "malformed COPY image"
            );
            pg.send(&image.replace('\\', "\\\\"))?;
        }
        pg.send("\\.")?;
        pg.send(&format!("CREATE TEMP TABLE stage_{n} ON COMMIT DROP AS SELECT x.* FROM pg_temp.input_{n},LATERAL jsonb_populate_record(NULL::{rel},body) x;
 ALTER TABLE pg_temp.stage_{n} ADD PRIMARY KEY ({id});
 SELECT NOT EXISTS(SELECT 1 FROM pg_temp.input_{n} i JOIN pg_temp.stage_{n} x ON i.body->>'{id}'=x.{id}::text
 WHERE (SELECT array_agg(k ORDER BY k) FROM jsonb_object_keys(i.body) k) IS DISTINCT FROM (SELECT array_agg(k ORDER BY k) FROM jsonb_object_keys(to_jsonb(x)) k));"))?;
        ensure!(pg.line()? == "t", "history column mismatch");
        *out = collect(
            pg,
            &format!("SELECT to_jsonb(x)::text FROM pg_temp.stage_{n} x"),
        )?;
        ensure!(input.len() == out.len(), "incomplete stage");
    }
    Ok(result)
}

pub(super) fn replace(pg: &mut impl Session) -> Result<()> {
    // Child deletes first. Never drop/recreate a parent whose key remains.
    for t in Table::ALL.into_iter().rev() {
        let n = t.name();
        let id = if t == Table::Settings { "key" } else { "id" };
        pg.send(&format!("DELETE FROM {} dst WHERE NOT EXISTS (SELECT 1 FROM pg_temp.stage_{n} s WHERE s.{id}=dst.{id});",relation(t)))?;
    }
    for t in Table::ALL {
        let rel = relation(t);
        let n = t.name();
        let id = if t == Table::Settings { "key" } else { "id" };
        // Columns are identifiers from the exact typed table, quoted on the
        // server. No caller input, SQL strings or row values go through logs.
        pg.send(&format!("DO $$ DECLARE cols text; vals text; BEGIN
 SELECT string_agg(quote_ident(attname),',' ORDER BY attnum),string_agg('s.'||quote_ident(attname),',' ORDER BY attnum)
 INTO cols,vals FROM pg_catalog.pg_attribute WHERE attrelid='{rel}'::regclass AND attnum>0 AND NOT attisdropped AND attname<>'{id}';
 EXECUTE format('UPDATE {rel} d SET (%s)=ROW(%s) FROM pg_temp.stage_{n} s WHERE d.{id}=s.{id} AND to_jsonb(d) IS DISTINCT FROM to_jsonb(s)',cols,vals);
 END $$;
 INSERT INTO {rel} SELECT s.* FROM pg_temp.stage_{n} s WHERE NOT EXISTS(SELECT 1 FROM {rel} d WHERE d.{id}=s.{id});"))?;
    }
    Ok(())
}

pub(super) fn advance(pg: &mut impl Session, next: Fence, checkpoint: [u8; 32]) -> Result<()> {
    pg.send(&format!("UPDATE public.deploy_owner SET executor='{}',generation={},checkpoint='{}' WHERE singleton AND paused RETURNING 'staged';",name(next.executor),next.generation,hex(checkpoint)))?;
    ensure!(pg.line()? == "staged", "owner change declined");
    Ok(())
}
pub(super) fn resume(pg: &mut impl Session, next: Fence, checkpoint: [u8; 32]) -> Result<()> {
    pg.send(&format!(
        "SELECT deploy_history.resume_writer('{}',{},'{}');",
        name(next.executor),
        next.generation,
        hex(checkpoint)
    ))?;
    ensure!(pg.line()?.is_empty(), "resume refused");
    Ok(())
}
pub(super) fn commit(pg: &mut impl Session) -> Result<()> {
    pg.send("COMMIT; SELECT 'done';")?;
    ensure!(pg.line()? == "done", "commit acknowledgement lost");
    Ok(())
}
