// tmarkdown_abi_check: parses corpus records through include/tmarkdown.h and
// prints each tree in the oracle's format, from the C interface alone, so
// the flat nodes can be compared with what cmark-gfm's getters return.
// The fence details and item indexes cmark_oracle prints are not in the
// interface; tools/abi_run.py drops them from the oracle's output.
//
// Usage:
//   tmarkdown_abi_check [--config tdesktop|full|commonmark] < corpus.mdc

#include "tmarkdown.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

#define CHECK(condition) \
	do { \
		if (!(condition)) { \
			fprintf(stderr, "check failed: %s\n", #condition); \
			exit(3); \
		} \
	} while (0)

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
	if (!ReadLine(line, sizeof(line))) {
		return 0;
	}
	CHECK(line[0] == '@' && line[1] == ' ');
	snprintf(record->id, sizeof(record->id), "%s", line + 2);
	CHECK(ReadLine(line, sizeof(line)));
	record->length = (size_t)strtoull(line, NULL, 10);
	record->data = (unsigned char *)malloc(record->length + 1);
	CHECK(fread(record->data, 1, record->length, stdin) == record->length);
	CHECK(getchar() == '\n');
	return 1;
}

static const uint8_t *Strings;
static size_t StringsLength;

static void PrintString(const char *key, TMarkdownString value) {
	CHECK((size_t)value.offset + value.length <= StringsLength);
	printf(" %s=\"", key);
	for (uint32_t i = 0; i != value.length; ++i) {
		const unsigned char c = Strings[value.offset + i];
		CHECK(c != 0);
		if (c >= 0x20 && c < 0x7f && c != '"' && c != '\\') {
			putchar(c);
		} else {
			printf("\\x%02x", c);
		}
	}
	putchar('"');
}

// cmark_node_get_type_string() of the node.
static const char *TypeString(const TMarkdownNode *node) {
	switch (node->type) {
	case TMARKDOWN_NODE_DOCUMENT: return "document";
	case TMARKDOWN_NODE_BLOCK_QUOTE: return "block_quote";
	case TMARKDOWN_NODE_LIST: return "list";
	case TMARKDOWN_NODE_ITEM:
		return (node->extension == TMARKDOWN_EXT_TASKLIST)
			? "tasklist"
			: "item";
	case TMARKDOWN_NODE_CODE_BLOCK: return "code_block";
	case TMARKDOWN_NODE_HTML_BLOCK: return "html_block";
	case TMARKDOWN_NODE_CUSTOM_BLOCK: return "custom_block";
	case TMARKDOWN_NODE_PARAGRAPH: return "paragraph";
	case TMARKDOWN_NODE_HEADING: return "heading";
	case TMARKDOWN_NODE_THEMATIC_BREAK: return "thematic_break";
	case TMARKDOWN_NODE_TABLE: return "table";
	case TMARKDOWN_NODE_TABLE_ROW:
		return node->table_header ? "table_header" : "table_row";
	case TMARKDOWN_NODE_TABLE_CELL: return "table_cell";
	case TMARKDOWN_NODE_TEXT: return "text";
	case TMARKDOWN_NODE_SOFTBREAK: return "softbreak";
	case TMARKDOWN_NODE_LINEBREAK: return "linebreak";
	case TMARKDOWN_NODE_CODE: return "code";
	case TMARKDOWN_NODE_HTML_INLINE: return "html_inline";
	case TMARKDOWN_NODE_CUSTOM_INLINE: return "custom_inline";
	case TMARKDOWN_NODE_EMPH: return "emph";
	case TMARKDOWN_NODE_STRONG: return "strong";
	case TMARKDOWN_NODE_LINK: return "link";
	case TMARKDOWN_NODE_IMAGE: return "image";
	case TMARKDOWN_NODE_STRIKETHROUGH: return "strikethrough";
	}
	return "<unknown>";
}

static int HasLiteral(const TMarkdownNode *node) {
	switch (node->type) {
	case TMARKDOWN_NODE_HTML_BLOCK:
	case TMARKDOWN_NODE_TEXT:
	case TMARKDOWN_NODE_HTML_INLINE:
	case TMARKDOWN_NODE_CODE:
	case TMARKDOWN_NODE_FOOTNOTE_REFERENCE:
	case TMARKDOWN_NODE_FOOTNOTE_DEFINITION:
	case TMARKDOWN_NODE_CODE_BLOCK:
		return 1;
	}
	return 0;
}

static void PrintNodes(const TMarkdownNode *nodes, size_t count) {
	// Preorder is the array order; the depth follows the parent links.
	int *depth = malloc(count * sizeof(int));
	for (size_t i = 0; i != count; ++i) {
		const TMarkdownNode *node = nodes + i;
		CHECK(i == 0 ? node->parent == -1 : (node->parent >= 0 && (size_t)node->parent < i));
		depth[i] = (i == 0) ? 0 : depth[node->parent] + 1;
		CHECK(node->next == -1 || ((size_t)node->next > i && nodes[node->next].parent == node->parent));
		printf("%d %s %d:%d-%d:%d",
			depth[i],
			TypeString(node),
			node->start_line,
			node->start_column,
			node->end_line,
			node->end_column);
		if (HasLiteral(node)) {
			PrintString("literal", node->literal);
		}
		switch (node->type) {
		case TMARKDOWN_NODE_LIST:
			printf(" list=%s delim=%s start=%d tight=%d",
				node->list_type == TMARKDOWN_BULLET_LIST ? "bullet"
					: node->list_type == TMARKDOWN_ORDERED_LIST ? "ordered"
					: "none",
				node->list_delimiter == TMARKDOWN_PERIOD_DELIM ? "period"
					: node->list_delimiter == TMARKDOWN_PAREN_DELIM ? "paren"
					: "none",
				node->list_start,
				node->list_tight);
			break;
		case TMARKDOWN_NODE_ITEM:
			if (node->extension == TMARKDOWN_EXT_TASKLIST) {
				printf(" checked=%d", node->task_checked);
			}
			break;
		case TMARKDOWN_NODE_CODE_BLOCK:
			PrintString("info", node->info);
			break;
		case TMARKDOWN_NODE_HEADING:
			printf(" level=%d", node->heading_level);
			break;
		case TMARKDOWN_NODE_LINK:
		case TMARKDOWN_NODE_IMAGE:
			PrintString("url", node->url);
			PrintString("title", node->title);
			break;
		case TMARKDOWN_NODE_FOOTNOTE_REFERENCE:
			if (node->footnote_definition >= 0) {
				const TMarkdownNode *definition
					= nodes + node->footnote_definition;
				CHECK(definition->type == TMARKDOWN_NODE_FOOTNOTE_DEFINITION);
				printf(" def=%d:%d", definition->start_line, definition->start_column);
				PrintString("def_literal", definition->literal);
			} else {
				printf(" def=null");
			}
			break;
		}
		if (node->type == TMARKDOWN_NODE_TABLE) {
			printf(" columns=%u align=", node->alignments.length);
			for (uint32_t c = 0; c != node->alignments.length; ++c) {
				const uint8_t a = Strings[node->alignments.offset + c];
				putchar(a ? a : '-');
			}
		} else if (node->type == TMARKDOWN_NODE_TABLE_ROW) {
			printf(" header=%d", node->table_header);
		}
		putchar('\n');
	}
	free(depth);
}

int main(int argc, char *argv[]) {
	const char *config = "tdesktop";
#ifdef _WIN32
	_setmode(_fileno(stdin), _O_BINARY);
	_setmode(_fileno(stdout), _O_BINARY);
#endif
	for (int i = 1; i < argc; ++i) {
		if (!strcmp(argv[i], "--config") && i + 1 < argc) {
			config = argv[++i];
		} else {
			fprintf(stderr, "unknown argument %s\n", argv[i]);
			return 2;
		}
	}
	const int full = !strcmp(config, "full");
	const int extended = full || !strcmp(config, "tdesktop");
	const uint32_t options = full
		? (TMARKDOWN_OPT_SOURCEPOS
			| TMARKDOWN_OPT_FOOTNOTES
			| TMARKDOWN_OPT_SMART
			| TMARKDOWN_OPT_LIBERAL_HTML_TAG
			| TMARKDOWN_OPT_VALIDATE_UTF8)
		: extended
		? (TMARKDOWN_OPT_DEFAULT
			| TMARKDOWN_OPT_SOURCEPOS
			| TMARKDOWN_OPT_FOOTNOTES
			| TMARKDOWN_OPT_STRIKETHROUGH_DOUBLE_TILDE)
		: (TMARKDOWN_OPT_DEFAULT | TMARKDOWN_OPT_SOURCEPOS);
	const uint32_t extensions = extended ? TMARKDOWN_EXT_ALL : 0;
	CHECK(sizeof(TMarkdownNode) == 92);
	Record record;
	while (ReadRecord(&record)) {
		TMarkdownDocument *document = tmarkdown_parse(
			record.data,
			record.length,
			options,
			extensions,
			0);
		printf("@ %s\n", record.id);
		if (tmarkdown_status(document) != TMARKDOWN_OK) {
			printf("null\n");
		} else {
			size_t count = 0;
			const TMarkdownNode *nodes = tmarkdown_nodes(document, &count);
			Strings = tmarkdown_strings(document, &StringsLength);
			CHECK(nodes
				&& count > 0
				&& nodes[0].type == TMARKDOWN_NODE_DOCUMENT);
			printf("ok\n");
			PrintNodes(nodes, count);
		}
		printf(".\n");
		tmarkdown_free(document);
		free(record.data);
	}
	return 0;
}
