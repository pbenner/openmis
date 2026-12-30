-- Fenced cleanup queries one private token at a time without scanning all chunks.
CREATE INDEX transfer_chunk_staging ON openmis_control.transfer_chunk(staging_token,transfer_id);
