# RustyHistorian glossary

Product vocabulary used in RustyHistorian's requirements and implementation.

| Term | Meaning |
| --- | --- |
| Tag | A configured industrial signal with an immutable tag ID and versioned metadata. Its display name and path can change during its lifetime. |
| Tag ID | A persistent identifier assigned by the Historian. A deletion retires the identity. A new tag with the retired name receives a new ID. |
| Tag revision | A durable version of the tag's configuration and retirement state. Admitted measurements retain the revision used when they were written. |
| Source | A registered producer or adapter identity authorized to submit events for selected tags. |
| Source epoch | A producer retry namespace allocated or registered by the Historian. Retiring it ends the ability to submit or replay events under it. |
| Measurement | A typed observation for a tag, including event time, reception time, quality and provenance. An observation can explicitly report an absent payload. |
| Event time | The instant assigned by the source to the observation. It is the basis for historical ordering, partitions and retention. |
| Reception time | The Historian's wall-clock timestamp at the first successful admission attempt. Replays return the original persisted event and preserve its reception time. |
| Source event ID | A producer label. Explicit original imports use it as an occurrence discriminator at a given source, tag and instant. Ordinary process identity is independent of the label. |
| Commit position | The Historian's monotonic commit sequence and row position within the commit. It resolves equal event times and tracks durable coverage independently of clocks. |
| Quality | The interpreted validity class of a measurement, stored with the original quality code and mapping identifier when provided. |
| Provenance | The source identity, source event ID, epoch, metadata revision and available original time and status representation tied to a measurement. |
| Duplicate | An equivalent submission under the selected identity contract. Process acquisition compares the retained original at the same source, tag and instant. |
| ORIGINAL | The source history before corrections, including separately identified same-time imports. |
| LATEST | Effective history after explicit revisions, with untouched originals elsewhere. Distinct from the last sample in a range. |
| Revision mask | An interval where a correction supersedes the underlying observations for effective retrieval. |
| Sender outbox | Durable pending transmissions held by the collector until confirmed by the historian. |
| Late measurement | A newly submitted observation whose event time is earlier than the accepted event-time high-water mark for its tag. Out-of-order batch input can also contain earlier times. |
| Backfill | Intentional submission of older measurements with explicit provenance and authorization. |
| Correction | A new, attributed point or range revision for a tag. Commit order resolves overlap. A revision can cover no current original, an existing interval or a later backfill. |
| Logging policy | A configured rule that determines which observations are selected for historical storage. |
| Deadband | An optional logging policy that can suppress small value changes. Quality changes require explicit treatment. |
| Lossless compression | A storage encoding that preserves every admitted field and value. |
| Downsampling | Materialization of a reduced historical representation, such as a fixed bucket summary, under an explicit policy. |
| Write-ahead log (WAL) | A durable record of admitted work from which the Historian can rebuild data that has yet to reach its historical representation. |
| Durable acknowledgement | A success response issued after server persistence and query visibility meet the agreed contract. |
| Store and Forward | A collector's persistent outbound queue for observations awaiting durable acknowledgement by the Historian. |
| Persisted frontier | The highest contiguous commit sequence covered by the active historical catalogue, including recorded retention decisions. |
| Query snapshot | The fixed combination of catalogue generation, metadata revision, historical files and committed recent rows used for one read. |
| Segment | An immutable historical file registered in the catalogue. |
| Compaction | The replacement of historical segments by new segments with equivalent logical contents, subject to separately recorded lifecycle decisions. |
| Retention | An authorized policy governing how long historical data remains queryable and when eligible storage can be reclaimed. |
| Missing | An interval or output with no usable observation evidence under the selected mode. |
| Invalid | An observation or derived output affected by known quality, payload or calculation constraints. |
| Unavailable | A result the Historian cannot establish because required data or state cannot be read or verified. |
