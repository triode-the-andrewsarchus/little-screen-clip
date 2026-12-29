"""Isolated, read-only schema and first batch reader. No SQL comes from the UI."""
import json
import sys

sys.path.insert(0, "/packages")
kind = sys.argv[1]
path = "/input"
size = 128
width = 32


def clean(v):
    if v is None:
        return "∅"
    if isinstance(v, bytes):
        return f"{len(v)} bytes"
    return str(v)[:120].replace("\n", " ")


def arrow():
    import pyarrow as pa
    import pyarrow.compute as pc
    if kind == "parquet":
        import pyarrow.parquet as pq
        source = pq.ParquetFile(path, memory_map=False, thrift_string_size_limit=8388608,
                                thrift_container_size_limit=262144)
        schema = source.schema_arrow
        batch = next(source.iter_batches(batch_size=size, use_threads=False,
                     columns=schema.names[:width]), None)
        info = f"{source.metadata.num_rows:,} rows · {source.metadata.num_row_groups} row groups"
    else:
        f = pa.OSFile(path, "rb")
        try:
            source = pa.ipc.open_file(f)
            schema = source.schema
            batch = source.get_batch(0) if source.num_record_batches else None
            info = f"{source.num_record_batches} IPC batches"
        except pa.ArrowInvalid:
            f.seek(0)
            stream = pa.ipc.open_stream(f)
            schema = stream.schema
            batch = next(iter(stream), None)
            info = "Arrow IPC stream"
    columns = []
    data = []
    for i, field in enumerate(schema):
        if i >= 1024:
            break
        stat = ""
        if batch is not None and i < min(batch.num_columns, width):
            col = batch.column(i).slice(0, size)
            stat = f"{col.null_count} nulls in sample"
            if pa.types.is_integer(col.type) or pa.types.is_floating(col.type):
                limits = pc.min_max(col).as_py()
                stat += f" · min {limits['min']} · max {limits['max']}"
            data.append([clean(item.as_py()) for item in col])
        columns.append([clean(field.name), clean(field.type), stat])
    return info, columns, list(zip(*data)), len(schema)


def database():
    import _duckdb as duckdb
    db = duckdb.connect(path, read_only=True, config={
        "enable_external_access": "false", "autoinstall_known_extensions": "false",
        "autoload_known_extensions": "false", "threads": "1", "async_threads": "1", "memory_limit": "256MB",
        "max_temp_directory_size": "0B"
    })
    tables = db.execute("""select schema_name, table_name, estimated_size
        from duckdb_tables() where not internal order by 1,2 limit 1024""").fetchall()
    if not tables:
        return "No user tables", [], [], 0
    schema, table, count = tables[0]
    # Only catalogued base tables are sampled. Quote identifiers independently.
    def quoted(s):
        return '"' + s.replace('"', '""') + '"'
    names = db.execute("""select column_name, data_type from duckdb_columns()
        where schema_name = ? and table_name = ? order by column_index limit 1024""",
        [schema, table]).fetchall()
    columns = [[clean(k), clean(t), ""] for k, t in names]
    projection = ",".join(quoted(k) for k, _ in names[:width])
    rows = db.execute(f"select {projection} from {quoted(schema)}.{quoted(table)} limit {size}").fetchall()
    for i, (name, typ) in enumerate(names[:width]):
        values = [r[i] for r in rows if r[i] is not None]
        stat = f"{len(rows)-len(values)} nulls in sample"
        if values and all(isinstance(v, (int, float)) for v in values):
            stat += f" · min {min(values)} · max {max(values)}"
        columns[i][2] = stat
    summary = f"{len(tables)} tables · sample from {clean(schema)}.{clean(table)} · ~{count} rows"
    columns.extend([[clean(t), "Table", f"{clean(s)} · ~{n} rows"] for s, t, n in tables[1:]])
    return summary, columns, [[clean(v) for v in row] for row in rows], len(names)


try:
    result = database() if kind in ("duckdb", "ddb") else arrow()
    print(json.dumps(result, ensure_ascii=False, allow_nan=False))
except Exception as exc:
    sys.exit(str(exc)[:512])
