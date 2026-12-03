/*
 * tmarkdown: the Markdown parser of cmark-gfm in safe Rust.
 *
 * A document is parsed once, and the handle keeps the tree cmark-gfm would
 * build, with the same source positions, as a flat array of nodes in
 * preorder, the root first, linked by indexes, until it is freed. Strings
 * are ranges of one byte array, not NUL-terminated.
 */
#ifndef TMARKDOWN_H
#define TMARKDOWN_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct TMarkdownDocument TMarkdownDocument;

enum TMarkdownStatus {
  /* Parsed. */
  TMARKDOWN_OK = 0,
  /* The parse passed its memory limit and was abandoned. */
  TMARKDOWN_MEMORY_LIMIT = 1,
  /* Invalid arguments. */
  TMARKDOWN_INVALID = 2,
  /* An engine failure that should never happen. */
  TMARKDOWN_INTERNAL = 3,
};

/* The options of cmark-gfm that change the tree, with its values. */
#define TMARKDOWN_OPT_DEFAULT 0
#define TMARKDOWN_OPT_SOURCEPOS (1 << 1)
#define TMARKDOWN_OPT_VALIDATE_UTF8 (1 << 9)
#define TMARKDOWN_OPT_SMART (1 << 10)
#define TMARKDOWN_OPT_LIBERAL_HTML_TAG (1 << 12)
#define TMARKDOWN_OPT_FOOTNOTES (1 << 13)
#define TMARKDOWN_OPT_STRIKETHROUGH_DOUBLE_TILDE (1 << 14)

/* The core extensions of cmark-gfm. Tagfilter changes only HTML output. */
#define TMARKDOWN_EXT_TABLE (1 << 0)
#define TMARKDOWN_EXT_STRIKETHROUGH (1 << 1)
#define TMARKDOWN_EXT_AUTOLINK (1 << 2)
#define TMARKDOWN_EXT_TAGFILTER (1 << 3)
#define TMARKDOWN_EXT_TASKLIST (1 << 4)
#define TMARKDOWN_EXT_ALL 0x1F

/*
 * cmark_node_type, in this order, with the extensions' node types after
 * the core ones. A table's first row, the header, is a TABLE_ROW with
 * table_header set (cmark's "table_header").
 */
enum TMarkdownNodeType {
  TMARKDOWN_NODE_NONE = 0,
  TMARKDOWN_NODE_DOCUMENT = 1,
  TMARKDOWN_NODE_BLOCK_QUOTE = 2,
  TMARKDOWN_NODE_LIST = 3,
  TMARKDOWN_NODE_ITEM = 4,
  TMARKDOWN_NODE_CODE_BLOCK = 5,
  TMARKDOWN_NODE_HTML_BLOCK = 6,
  TMARKDOWN_NODE_CUSTOM_BLOCK = 7,
  TMARKDOWN_NODE_PARAGRAPH = 8,
  TMARKDOWN_NODE_HEADING = 9,
  TMARKDOWN_NODE_THEMATIC_BREAK = 10,
  TMARKDOWN_NODE_FOOTNOTE_DEFINITION = 11,
  TMARKDOWN_NODE_TABLE = 12,
  TMARKDOWN_NODE_TABLE_ROW = 13,
  TMARKDOWN_NODE_TABLE_CELL = 14,
  TMARKDOWN_NODE_TEXT = 15,
  TMARKDOWN_NODE_SOFTBREAK = 16,
  TMARKDOWN_NODE_LINEBREAK = 17,
  TMARKDOWN_NODE_CODE = 18,
  TMARKDOWN_NODE_HTML_INLINE = 19,
  TMARKDOWN_NODE_CUSTOM_INLINE = 20,
  TMARKDOWN_NODE_EMPH = 21,
  TMARKDOWN_NODE_STRONG = 22,
  TMARKDOWN_NODE_LINK = 23,
  TMARKDOWN_NODE_IMAGE = 24,
  TMARKDOWN_NODE_FOOTNOTE_REFERENCE = 25,
  TMARKDOWN_NODE_STRIKETHROUGH = 26,
};

/* cmark_list_type and cmark_delim_type. */
enum TMarkdownListType {
  TMARKDOWN_NO_LIST = 0,
  TMARKDOWN_BULLET_LIST = 1,
  TMARKDOWN_ORDERED_LIST = 2,
};

enum TMarkdownDelimiter {
  TMARKDOWN_NO_DELIM = 0,
  TMARKDOWN_PERIOD_DELIM = 1,
  TMARKDOWN_PAREN_DELIM = 2,
};

/* Bytes of tmarkdown_strings(). */
typedef struct TMarkdownString {
  uint32_t offset;
  uint32_t length;
} TMarkdownString;

/*
 * A node. Links are indexes into the node array, -1 for none. Strings are
 * empty where cmark's getter returns NULL, and end where the NUL-terminated
 * string cmark returns would end.
 */
typedef struct TMarkdownNode {
  /* TMarkdownNodeType. */
  uint8_t type;
  /* The TMARKDOWN_EXT_ flag of the extension that made the node (tables,
   * strikethrough) or marked it (a task list item), or 0. */
  uint8_t extension;
  /* Lists and items: TMarkdownListType, TMarkdownDelimiter. */
  uint8_t list_type;
  uint8_t list_delimiter;
  /* Lists: cmark_node_get_list_tight(). */
  uint8_t list_tight;
  /* Task list items: cmark_gfm_extensions_get_tasklist_item_checked(). */
  uint8_t task_checked;
  /* Table rows: cmark_gfm_extensions_get_table_row_is_header(). */
  uint8_t table_header;
  /* Headings: cmark_node_get_heading_level(). */
  uint8_t heading_level;
  int32_t parent;
  int32_t first_child;
  int32_t last_child;
  int32_t prev;
  int32_t next;
  /* cmark_node_get_start_line() and the others. */
  int32_t start_line;
  int32_t start_column;
  int32_t end_line;
  int32_t end_column;
  /* Lists and items: cmark_node_get_list_start(). */
  int32_t list_start;
  /* Footnote references: cmark_node_parent_footnote_def(), or -1. */
  int32_t footnote_definition;
  /* cmark_node_get_literal(). */
  TMarkdownString literal;
  /* Code blocks: cmark_node_get_fence_info(). */
  TMarkdownString info;
  /* Links and images: cmark_node_get_url(), cmark_node_get_title(). */
  TMarkdownString url;
  TMarkdownString title;
  /* Tables: cmark_gfm_extensions_get_table_alignments(), one byte per
   * column, 'l', 'c', 'r' or 0; its length is the column count. */
  TMarkdownString alignments;
} TMarkdownNode;

/*
 * cmark_parser_feed() and cmark_parser_finish() of a parser with these
 * options and extensions attached. data may be NULL when length is 0. A
 * memory_limit other than 0 abandons the parse once it holds more than
 * that many bytes. Never returns NULL: check tmarkdown_status(). Free the
 * result with tmarkdown_free().
 */
TMarkdownDocument *tmarkdown_parse(
  const uint8_t *data,
  size_t length,
  uint32_t options,
  uint32_t extensions,
  size_t memory_limit);

void tmarkdown_free(TMarkdownDocument *document);

int32_t tmarkdown_status(const TMarkdownDocument *document);

/* The nodes, the root first; NULL and 0 unless the status is TMARKDOWN_OK.
 * count may be NULL. */
const TMarkdownNode *tmarkdown_nodes(
  const TMarkdownDocument *document,
  size_t *count);

/* The bytes the nodes' strings are ranges of; length may be NULL. */
const uint8_t *tmarkdown_strings(
  const TMarkdownDocument *document,
  size_t *length);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* TMARKDOWN_H */
