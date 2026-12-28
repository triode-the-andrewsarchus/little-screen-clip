# Developer tools

Press **F8**. Start with a small example, compare the source and result, then copy the part you need in the desktop app. **Left hand** fills supported editors from a text card. The examples have no access to your desktop clipboard.

## Regex

Enter a pattern and a few test lines. Look at the highlighted matches, then inspect captures before editing the replacement. Try matching the digits in a departure time with `[0-9]+`.

![Regex in the Developer section](screen:tool-regex)

## Structured data

Set the source format and paste a small object such as `{"pier":4,"open":true}`. Resolve any parse error before choosing an output format. Compare how each format represents numbers and booleans.

For **Cap’n Proto**, **Protobuf** or **C struct**, choose **Definition** to translate a type or generate a template. With a document as input, choose a target definition to infer fields from one record. Check the names, order, widths and field numbers before choosing **Use for bytes**. New definitions assign fresh field numbers and may change names or lose defaults and array lengths.

To read bytes, choose **Protobuf → Bytes → Hex** on the left and **JSON** on the right. Press **Example** or enter `message Packet { uint32 id = 1; }` above `08 96 01`. The result is `{"id":150}`. Press **Use as input** to edit the JSON and encode it with the original definition. Change the ID to 1 and look for `0801`. To convert bytes directly, provide both definitions with matching field names.

- **Protobuf** reads one message without a length prefix. **Cap’n Proto** reads a framed message, optionally packed. Use the first message or struct as the root. Paste self-contained definitions without imports. Binary fields inside documents use Base64.
- **C struct** uses the last struct as the root. Choose the byte order and either natural LP64 alignment or **Packed**. Writes zero the padding. Use `char[N]` for UTF-8 text up to the first NUL and `uint8_t[N]` for raw bytes. Generated C strings default to 64 bytes when no length is known.
- Use scalar fields, nested records and one-dimensional scalar arrays or lists. Recursive records, unions, pointers, bit-fields, Protobuf maps, enums and `oneof`, and explicit Cap’n Proto defaults are unsupported.

![Structured data in the Developer section](screen:tool-structured-data)

## Encode

Pick a representation and a direction. Encode a short phrase as Base64, then use the result as input to **Decode**. Compare **URL** with **HTML** for spaces and special characters.

![Encode in the Developer section](screen:tool-encode)

## Hashes

Choose text or a local file as the input. Compare the complete checksum with a supplied value using the same algorithm. For text, check trailing newlines if an otherwise identical copy differs.

![Hashes in the Developer section](screen:tool-hashes)

## Timestamp

Use **Now** to freeze one instant and compare the Unix, local and UTC readouts. Check the time unit before entering a numeric timestamp. The refresh selector changes how often live values update.

![Timestamp in the Developer section](screen:tool-timestamp)

## UUID

Generate an identifier or paste an existing one into the inspector. Check the version before interpreting any time fields. Compare random identifiers with time-ordered ones.

![UUID in the Developer section](screen:tool-uuid)

## Systemd

Edit a service and its timer together. Read the generated unit text and check the upcoming run times, particularly where a schedule crosses midnight. The preview does not install a service.

![Systemd in the Developer section](screen:tool-systemd)

## SQLite

Load a table on the desktop and inspect its column names. Start with a query that returns just a few rows, then add a filter and compare the result with the source table.

![SQLite in the Developer section](screen:tool-sqlite)

## Generate

In **Table**, edit a field or choose **Add field** and search by type. Set a row count and compare samples. Change the seed to vary generated values, then choose CSV, TSV, JSON or SQL for export.

![Generate in the Developer section](screen:tool-generate)
