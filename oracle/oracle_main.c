// tmarkdown's oracle: cmark-gfm at tdesktop's pin, printing every node
// attribute its public API exposes, in the format the Rust engine prints,
// so the two can be compared byte for byte.
//
// Usage:
//   cmark_oracle [--config tdesktop|commonmark] < corpus.mdc
//   cmark_oracle --scan < scans.mdc
//
// Input records:  "@ <id>\n<length>\n<bytes>\n"
// Parse output:   "@ <id>\n" then "ok" or "null", one line per node
//                 (pre-order) and ".\n"
// Scan input:     the bytes are "<scanner name>\n<subject>"
// Scan output:    "<id> <match length>\n"

#include "cmark-gfm.h"
#include "cmark-gfm-core-extensions.h"
#include "chunk.h"
#include "ext_scanners.h"
#include "scanners.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

typedef struct {
	char id[1024];
	unsigned char *data;
	size_t length;
} Record;

static int ReadLine(char *buffer, size_t size) {
	size_t used = 0;
	int ch;
	while ((ch = getchar()) != EOF) {
		if (ch == '\n') {
			buffer[used] = 0;
			return 1;
		}
		if (used + 1 < size) {
			buffer[used++] = (char)ch;
		}
	}
	buffer[used] = 0;
	return used > 0;
}

static int ReadRecord(Record *record) {
	char line[1100];
	char *end = NULL;
	if (!ReadLine(line, sizeof(line))) {
		return 0;
	}
	if (line[0] != '@' || line[1] != ' ') {
		fprintf(stderr, "bad record header: %s\n", line);
		exit(2);
	}
	snprintf(record->id, sizeof(record->id), "%s", line + 2);
	if (!ReadLine(line, sizeof(line))) {
		fprintf(stderr, "missing length for %s\n", record->id);
		exit(2);
	}
	record->length = (size_t)strtoull(line, &end, 10);
	record->data = (unsigned char *)malloc(record->length + 1);
	if (fread(record->data, 1, record->length, stdin) != record->length) {
		fprintf(stderr, "short record %s\n", record->id);
		exit(2);
	}
	record->data[record->length] = 0;
	if (getchar() != '\n') {
		fprintf(stderr, "record %s does not end with a newline\n", record->id);
		exit(2);
	}
	return 1;
}

static void PrintEscaped(const char *text) {
	const unsigned char *p = (const unsigned char *)text;
	putchar('"');
	for (; *p; ++p) {
		if (*p >= 0x20 && *p < 0x7f && *p != '"' && *p != '\\') {
			putchar(*p);
		} else {
			printf("\\x%02x", *p);
		}
	}
	putchar('"');
}

static void PrintString(const char *key, const char *value) {
	printf(" %s=", key);
	if (value) {
		PrintEscaped(value);
	} else {
		printf("null");
	}
}

static const char *ListType(cmark_list_type type) {
	switch (type) {
	case CMARK_BULLET_LIST: return "bullet";
	case CMARK_ORDERED_LIST: return "ordered";
	default: return "none";
	}
}

static const char *ListDelim(cmark_delim_type delim) {
	switch (delim) {
	case CMARK_PERIOD_DELIM: return "period";
	case CMARK_PAREN_DELIM: return "paren";
	default: return "none";
	}
}

static void PrintNode(cmark_node *node, int depth) {
	const char *kind = cmark_node_get_type_string(node);
	const cmark_node_type type = cmark_node_get_type(node);
	const char *literal = cmark_node_get_literal(node);
	printf("%d %s %d:%d-%d:%d",
		depth,
		kind,
		cmark_node_get_start_line(node),
		cmark_node_get_start_column(node),
		cmark_node_get_end_line(node),
		cmark_node_get_end_column(node));
	if (literal) {
		PrintString("literal", literal);
	}
	switch (type) {
	case CMARK_NODE_LIST:
		printf(" list=%s delim=%s start=%d tight=%d",
			ListType(cmark_node_get_list_type(node)),
			ListDelim(cmark_node_get_list_delim(node)),
			cmark_node_get_list_start(node),
			cmark_node_get_list_tight(node));
		break;
	case CMARK_NODE_ITEM:
		printf(" index=%d", cmark_node_get_item_index(node));
		if (!strcmp(kind, "tasklist")) {
			printf(" checked=%d",
				cmark_gfm_extensions_get_tasklist_item_checked(node) ? 1 : 0);
		}
		break;
	case CMARK_NODE_CODE_BLOCK: {
		int length = 0, offset = 0;
		char character = 0;
		const int fenced = cmark_node_get_fenced(
			node,
			&length,
			&offset,
			&character);
		PrintString("info", cmark_node_get_fence_info(node));
		printf(" fenced=%d length=%d offset=%d char=%d",
			fenced,
			length,
			offset,
			(int)(unsigned char)character);
	} break;
	case CMARK_NODE_HEADING:
		printf(" level=%d", cmark_node_get_heading_level(node));
		break;
	case CMARK_NODE_LINK:
	case CMARK_NODE_IMAGE:
		PrintString("url", cmark_node_get_url(node));
		PrintString("title", cmark_node_get_title(node));
		break;
	case CMARK_NODE_FOOTNOTE_REFERENCE: {
		cmark_node *parent = cmark_node_parent_footnote_def(node);
		if (parent) {
			printf(" def=%d:%d",
				cmark_node_get_start_line(parent),
				cmark_node_get_start_column(parent));
			PrintString("def_literal", cmark_node_get_literal(parent));
		} else {
			printf(" def=null");
		}
	} break;
	case CMARK_NODE_CUSTOM_BLOCK:
	case CMARK_NODE_CUSTOM_INLINE:
		PrintString("on_enter", cmark_node_get_on_enter(node));
		PrintString("on_exit", cmark_node_get_on_exit(node));
		break;
	default:
		break;
	}
	if (!strcmp(kind, "table")) {
		const uint16_t columns = cmark_gfm_extensions_get_table_columns(node);
		const uint8_t *alignments = cmark_gfm_extensions_get_table_alignments(
			node);
		printf(" columns=%d align=", (int)columns);
		for (uint16_t i = 0; i != columns; ++i) {
			putchar(alignments && alignments[i] ? (char)alignments[i] : '-');
		}
	} else if (!strcmp(kind, "table_header") || !strcmp(kind, "table_row")) {
		printf(" header=%d", cmark_gfm_extensions_get_table_row_is_header(node));
	}
	putchar('\n');
	for (cmark_node *child = cmark_node_first_child(node);
		child;
		child = cmark_node_next(child)) {
		PrintNode(child, depth + 1);
	}
}

static int Options(const char *config) {
	if (!strcmp(config, "tdesktop")) {
		return CMARK_OPT_DEFAULT
			| CMARK_OPT_SOURCEPOS
			| CMARK_OPT_FOOTNOTES
			| CMARK_OPT_STRIKETHROUGH_DOUBLE_TILDE;
	}
	return CMARK_OPT_DEFAULT | CMARK_OPT_SOURCEPOS;
}

static int Extended(const char *config) {
	return !strcmp(config, "tdesktop");
}

static void Parse(const Record *record, const char *config) {
	static const char *extensions[] = {
		"table",
		"strikethrough",
		"autolink",
		"tagfilter",
		"tasklist",
	};
	cmark_parser *parser = cmark_parser_new(Options(config));
	if (Extended(config)) {
		for (size_t i = 0; i != sizeof(extensions) / sizeof(extensions[0]); ++i) {
			cmark_syntax_extension *extension = cmark_find_syntax_extension(
				extensions[i]);
			if (!extension
				|| !cmark_parser_attach_syntax_extension(parser, extension)) {
				fprintf(stderr, "no extension %s\n", extensions[i]);
				exit(2);
			}
		}
	}
	cmark_parser_feed(parser, (const char *)record->data, record->length);
	cmark_node *root = cmark_parser_finish(parser);
	printf("@ %s\n", record->id);
	if (!root) {
		printf("null\n");
	} else {
		printf("ok\n");
		PrintNode(root, 0);
		cmark_node_free(root);
	}
	printf(".\n");
	cmark_parser_free(parser);
}

typedef struct {
	const char *name;
	bufsize_t (*scanner)(const unsigned char *);
} Scanner;

static const Scanner kScanners[] = {
	{ "scheme", _scan_scheme },
	{ "autolink_uri", _scan_autolink_uri },
	{ "autolink_email", _scan_autolink_email },
	{ "html_tag", _scan_html_tag },
	{ "liberal_html_tag", _scan_liberal_html_tag },
	{ "html_comment", _scan_html_comment },
	{ "html_pi", _scan_html_pi },
	{ "html_declaration", _scan_html_declaration },
	{ "html_cdata", _scan_html_cdata },
	{ "html_block_start", _scan_html_block_start },
	{ "html_block_start_7", _scan_html_block_start_7 },
	{ "html_block_end_1", _scan_html_block_end_1 },
	{ "html_block_end_2", _scan_html_block_end_2 },
	{ "html_block_end_3", _scan_html_block_end_3 },
	{ "html_block_end_4", _scan_html_block_end_4 },
	{ "html_block_end_5", _scan_html_block_end_5 },
	{ "link_title", _scan_link_title },
	{ "spacechars", _scan_spacechars },
	{ "atx_heading_start", _scan_atx_heading_start },
	{ "setext_heading_line", _scan_setext_heading_line },
	{ "open_code_fence", _scan_open_code_fence },
	{ "close_code_fence", _scan_close_code_fence },
	{ "entity", _scan_entity },
	{ "dangerous_url", _scan_dangerous_url },
	{ "footnote_definition", _scan_footnote_definition },
	{ "table_start", _scan_table_start },
	{ "table_cell", _scan_table_cell },
	{ "table_cell_end", _scan_table_cell_end },
	{ "table_row_end", _scan_table_row_end },
	{ "tasklist", _scan_tasklist },
};

static void Scan(const Record *record) {
	const unsigned char *newline = memchr(record->data, '\n', record->length);
	if (!newline) {
		fprintf(stderr, "scan record %s has no scanner name\n", record->id);
		exit(2);
	}
	const size_t nameLength = (size_t)(newline - record->data);
	for (size_t i = 0; i != sizeof(kScanners) / sizeof(kScanners[0]); ++i) {
		if (strlen(kScanners[i].name) == nameLength
			&& !memcmp(kScanners[i].name, record->data, nameLength)) {
			// The subject is NUL-terminated, as _scan_at() terminates it.
			printf("%s %d\n", record->id, (int)kScanners[i].scanner(newline + 1));
			return;
		}
	}
	fprintf(stderr, "unknown scanner in %s\n", record->id);
	exit(2);
}

int main(int argc, char *argv[]) {
	const char *config = "tdesktop";
	int scan = 0;
#ifdef _WIN32
	_setmode(_fileno(stdin), _O_BINARY);
	_setmode(_fileno(stdout), _O_BINARY);
#endif
	for (int i = 1; i < argc; ++i) {
		if (!strcmp(argv[i], "--scan")) {
			scan = 1;
		} else if (!strcmp(argv[i], "--config") && i + 1 < argc) {
			config = argv[++i];
		} else {
			fprintf(stderr, "unknown argument %s\n", argv[i]);
			return 2;
		}
	}
	cmark_gfm_core_extensions_ensure_registered();
	Record record;
	while (ReadRecord(&record)) {
		if (scan) {
			Scan(&record);
		} else {
			Parse(&record, config);
		}
		free(record.data);
		fflush(stdout);
	}
	return 0;
}
