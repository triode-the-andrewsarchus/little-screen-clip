"""Page through data inside a disposable, read-only process. No user SQL."""

import json
import sys

sys.path.insert(0, "/packages")
kind = sys.argv[1]
path = "/input"
size, width = 128, 32
catalog = sys.argv[2] == "catalog"
if not catalog:
    offset, section, left = int(sys.argv[2]) * size, int(sys.argv[3]), int(sys.argv[4]) * width


def clean(v):
    if v is None:
        return None
    if isinstance(v, bytes):
        return f"{len(v)} bytes · {v[:128].hex()}" + (" … [clipped]" if len(v) > 128 else "")
    text = str(v)
    # Keep a full 128 x 32 page below the process output limit even for
    # strings with JSON escapes, while preserving newlines in the tooltip.
    prefix = text[:768]
    while len(json.dumps(prefix, ensure_ascii=False).encode()) > 768:
        prefix = prefix[:len(prefix) // 2]
    return prefix + " … [clipped]" if len(prefix) < len(text) else text


def window(batches, skip):
    pending = size + 1
    for batch in batches:
        if skip >= batch.num_rows:
            skip -= batch.num_rows
            continue
        fragment = batch.slice(skip, pending)
        yield fragment
        skip = 0
        pending -= fragment.num_rows
        if not pending:
            break


def arrow():
    import pyarrow as pa

    if kind == "parquet":
        import pyarrow.parquet as pq

        source = pq.ParquetFile(
            path,
            memory_map=False,
            thrift_string_size_limit=8388608,
            thrift_container_size_limit=262144,
        )
        schema = source.schema_arrow
        if catalog:
            return dict(columns=len(schema), rows=source.metadata.num_rows, groups=source.metadata.num_row_groups)
        names = schema.names[left : left + width]
        first, start = 0, 0
        for group in range(source.num_row_groups):
            length = source.metadata.row_group(group).num_rows
            if start + length > offset:
                break
            start += length
            first += 1
        batches = source.iter_batches(
            batch_size=1024,
            use_threads=False,
            row_groups=list(range(first, source.num_row_groups)),
            columns=names,
        )
        info = f"{source.metadata.num_rows:,} rows · {source.metadata.num_row_groups} row groups"
    else:
        f = pa.OSFile(path, "rb")
        start = 0
        try:
            source = pa.ipc.open_file(f)
            schema = source.schema
            batches = (source.get_batch(i) for i in range(source.num_record_batches))
            info = f"{source.num_record_batches} IPC batches"
        except pa.ArrowInvalid:
            f.seek(0)
            source = pa.ipc.open_stream(f)
            schema = source.schema
            batches = iter(source)
            info = "Arrow IPC stream"
    if catalog:
        return dict(columns=len(schema), groups=getattr(source, "num_record_batches", None))
    return arrow_page(schema, info, batches, start)


def arrow_page(schema, info, batches, start):
    import pyarrow as pa
    import pyarrow.compute as pc

    fields = list(schema)[left : left + width]
    parts = list(window(batches, offset - start))
    columns, data = [], []
    for i, field in enumerate(fields):
        stat = ""
        if parts:
            index = i if kind == "parquet" else i + left
            col = pa.chunked_array([part.column(index) for part in parts]).slice(0, size)
            stat = f"{col.null_count} nulls on page"
            if pa.types.is_integer(col.type) or pa.types.is_floating(col.type):
                limits = pc.min_max(col).as_py()
                stat += f" · min {limits['min']} · max {limits['max']}"
            data.append([clean(item.as_py()) for item in col])
        columns.append([clean(field.name), clean(field.type), stat])
    return dict(
        info=info,
        columns=columns,
        values=list(zip(*data)),
        count=len(schema),
        more=sum(p.num_rows for p in parts) > size,
        sections=[],
    )


def database():
    import _duckdb as duckdb

    db = duckdb.connect(
        path,
        read_only=True,
        config={
            "enable_external_access": "false",
            "autoinstall_known_extensions": "false",
            "autoload_known_extensions": "false",
            "threads": "1",
            "async_threads": "1",
            "memory_limit": "256MB",
            "max_temp_directory_size": "0B",
        },
    )
    if catalog:
        tables, records = db.execute(
            "select count(*),coalesce(sum(estimated_size),0) from duckdb_tables() where not internal"
        ).fetchone()
        indexes = db.execute("select count(*) from duckdb_indexes()").fetchone()[0]
        views = db.execute("select count(*) from duckdb_views() where not internal").fetchone()[0]
        return dict(tables=tables, rows=records, indexes=indexes, views=views, estimated=True)
    return database_page(db)


def database_page(db):
    tables = db.execute("""select schema_name, table_name, estimated_size from duckdb_tables()
        where not internal order by 1,2 limit 1024""").fetchall()
    views = db.execute(
        "select schema_name,view_name from duckdb_views() where not internal order by 1,2 limit 1024"
    ).fetchall()
    sections = [f"{clean(s)}.{clean(t)}" for s, t, _ in tables]
    objects = [[clean(t), "View", clean(s)] for s, t in views]
    if not tables:
        return dict(
            info="No user tables", columns=objects, values=[], count=0, more=False, sections=[]
        )
    schema, table, count = tables[section]

    def quoted(s):
        return '"' + s.replace('"', '""') + '"'

    names = db.execute(
        """select column_name, data_type, count(*) over() from duckdb_columns()
        where schema_name = ? and table_name = ? order by column_index limit ? offset ?""",
        [schema, table, width, left],
    ).fetchall()
    columns = [[clean(k), clean(t), ""] for k, t, _ in names]
    projection = ",".join(quoted(k) for k, _, _ in names)
    rows = db.execute(
        f"select {projection} from {quoted(schema)}.{quoted(table)} limit ? offset ?",
        [size + 1, offset],
    ).fetchall()
    for i, _ in enumerate(names):
        values = [r[i] for r in rows[:size] if r[i] is not None]
        stat = f"{len(rows[:size]) - len(values)} nulls on page"
        if values and all(isinstance(v, (int, float)) for v in values):
            stat += f" · min {min(values)} · max {max(values)}"
        columns[i][2] = stat
    summary = f"{len(tables)} tables · {sections[section]} · ~{count} rows · {len(views)} views"
    objects.extend([[clean(t), "Table", f"{clean(s)} · ~{n} rows"] for s, t, n in tables])
    return dict(
        info=summary,
        columns=columns + objects,
        values=[[clean(v) for v in r] for r in rows[:size]],
        count=names[0][2],
        more=len(rows) > size,
        sections=sections,
    )


try:
    result = database() if kind in ("duckdb", "ddb") else arrow()
    print(json.dumps(result, ensure_ascii=False, allow_nan=False))
except Exception as exc:
    sys.exit(str(exc)[:512])
