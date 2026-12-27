#!/bin/sh
# SubQuery's historical state (block ranges) needs btree_gist.
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" <<SQL
CREATE EXTENSION IF NOT EXISTS btree_gist;
SQL
