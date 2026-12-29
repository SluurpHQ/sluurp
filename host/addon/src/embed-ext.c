/*
 * embed(text) as a SQLite function, for another SQLite to load from this addon (Bun's, through loadExtension):
 * the text's vector by the embeddings model the addon has loaded (useModel), as a FLOAT32 blob that
 * sqlite-vector reads. embed(text, 'query') embeds a search query rather than a document.
 */
#include "sqlite3ext.h"
SQLITE_EXTENSION_INIT1

#include <stdlib.h>
#include <string.h>

/* Made by the addon (Rust): the vector's length, or -1 with no model (the reason in `why`). */
extern int sluurp_embed_into(const char *text, int len, int query, float **out, char **why);
extern void sluurp_embed_free(float *vector, char *why);

static void embed(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
  if (sqlite3_value_type(argv[0]) == SQLITE_NULL) {
    sqlite3_result_null(ctx);
    return;
  }
  const char *text = (const char *)sqlite3_value_text(argv[0]);
  int len = sqlite3_value_bytes(argv[0]);
  int query = argc > 1 && sqlite3_value_text(argv[1]) && strcmp((const char *)sqlite3_value_text(argv[1]), "query") == 0;
  float *vector = NULL;
  char *why = NULL;
  int dim = sluurp_embed_into(text, len, query, &vector, &why);
  if (dim < 0) {
    sqlite3_result_error(ctx, why ? why : "embed: no model", -1);
  } else {
    sqlite3_result_blob(ctx, vector, dim * (int)sizeof(float), SQLITE_TRANSIENT);
  }
  sluurp_embed_free(vector, why);
}

int sluurp_embed_ext_init(sqlite3 *db, char **err, const sqlite3_api_routines *api) {
  SQLITE_EXTENSION_INIT2(api);
  (void)err;
  int flags = SQLITE_UTF8 | SQLITE_INNOCUOUS;
  int rc = sqlite3_create_function(db, "embed", 1, flags, NULL, embed, NULL, NULL);
  if (rc == SQLITE_OK) rc = sqlite3_create_function(db, "embed", 2, flags, NULL, embed, NULL, NULL);
  return rc;
}
