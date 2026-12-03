// tmarkdown's utility oracle: cmark-gfm's character class, UTF-8 and HTML
// entity functions, called directly, so the Rust ports can be compared
// byte for byte.
//
// Usage:
//   cmark_util_oracle < utils.mdc
//   cmark_util_oracle --sweep
//
// Input records:  "@ <id>\n<length>\n<bytes>\n", the bytes being
//                 "<function>\n<subject>"
// Record output:  "<id>\t<return value>\t<hex of the output bytes>\n"
// Sweep output:   the exhaustive summaries engine/tests/utils.rs rebuilds,
//                 see Sweep() below.

#include "buffer.h"
#include "cmark_ctype.h"
#include "houdini.h"
#include "utf8.h"

#include <stdint.h>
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

static void PrintHex(const unsigned char *data, size_t length) {
	for (size_t i = 0; i != length; ++i) {
		printf("%02x", data[i]);
	}
}

// The subject of the code point functions: a decimal number, maybe negative.
static int32_t Number(const unsigned char *subject) {
	return (int32_t)strtoll((const char *)subject, NULL, 10);
}

typedef int (*CtypeFunction)(char);

typedef struct {
	const char *name;
	CtypeFunction function;
} Ctype;

static const Ctype kCtypes[] = {
	{ "isspace", cmark_isspace },
	{ "ispunct", cmark_ispunct },
	{ "isalnum", cmark_isalnum },
	{ "isdigit", cmark_isdigit },
	{ "isalpha", cmark_isalpha },
};
#define CTYPES_COUNT (sizeof(kCtypes) / sizeof(kCtypes[0]))

static void Run(const Record *record, cmark_strbuf *out) {
	const unsigned char *newline = memchr(record->data, '\n', record->length);
	if (!newline) {
		fprintf(stderr, "record %s has no function name\n", record->id);
		exit(2);
	}
	const size_t nameLength = (size_t)(newline - record->data);
	char name[64];
	if (nameLength >= sizeof(name)) {
		fprintf(stderr, "bad function name in %s\n", record->id);
		exit(2);
	}
	memcpy(name, record->data, nameLength);
	name[nameLength] = 0;
	const unsigned char *subject = newline + 1;
	const bufsize_t size = (bufsize_t)(record->length - nameLength - 1);
	char ret[64] = "-";

	cmark_strbuf_clear(out);
	if (!strcmp(name, "iterate")) {
		// The return value is for the whole subject, the output lists every
		// shorter suffix down to the empty one as "<length>,<code point>;".
		for (bufsize_t from = 0; from <= size; ++from) {
			int32_t uc = 0;
			const int length = cmark_utf8proc_iterate(
				subject + from,
				size - from,
				&uc);
			char text[32];
			snprintf(text, sizeof(text), "%d,%d", length, (int)uc);
			if (!from) {
				snprintf(ret, sizeof(ret), "%s", text);
			} else {
				cmark_strbuf_puts(out, text);
				cmark_strbuf_putc(out, ';');
			}
		}
	} else if (!strcmp(name, "encode_char")) {
		cmark_utf8proc_encode_char(Number(subject), out);
	} else if (!strcmp(name, "check")) {
		cmark_utf8proc_check(out, subject, size);
	} else if (!strcmp(name, "case_fold")) {
		cmark_utf8proc_case_fold(out, subject, size);
	} else if (!strcmp(name, "is_space")) {
		snprintf(ret, sizeof(ret), "%d", cmark_utf8proc_is_space(Number(subject)));
	} else if (!strcmp(name, "is_punctuation")) {
		snprintf(
			ret,
			sizeof(ret),
			"%d",
			cmark_utf8proc_is_punctuation(Number(subject)));
	} else if (!strcmp(name, "unescape_ent")) {
		snprintf(ret, sizeof(ret), "%d", (int)houdini_unescape_ent(out, subject, size));
	} else if (!strcmp(name, "unescape_html")) {
		snprintf(ret, sizeof(ret), "%d", houdini_unescape_html(out, subject, size));
	} else if (!strcmp(name, "unescape_html_f")) {
		houdini_unescape_html_f(out, subject, size);
	} else {
		// A character class: the count of bytes in it, and a 0 or 1 byte
		// for each subject byte.
		size_t i = 0;
		while (i != CTYPES_COUNT && strcmp(kCtypes[i].name, name)) {
			++i;
		}
		if (i == CTYPES_COUNT) {
			fprintf(stderr, "unknown function in %s\n", record->id);
			exit(2);
		}
		int count = 0;
		for (bufsize_t j = 0; j != size; ++j) {
			const int in = kCtypes[i].function((char)subject[j]) ? 1 : 0;
			count += in;
			cmark_strbuf_putc(out, in);
		}
		snprintf(ret, sizeof(ret), "%d", count);
	}
	printf("%s\t%s\t", record->id, ret);
	PrintHex(out->ptr, (size_t)out->size);
	putchar('\n');
}

// FNV-1a, 64 bit: the sweeps digest their outputs with it.
static const uint64_t kFnvOffset = 0xcbf29ce484222325ULL;

static uint64_t Fnv(uint64_t hash, const unsigned char *data, size_t length) {
	for (size_t i = 0; i != length; ++i) {
		hash = (hash ^ data[i]) * 0x100000001b3ULL;
	}
	return hash;
}

static uint64_t FnvU32(uint64_t hash, uint32_t value) {
	unsigned char bytes[4] = {
		(unsigned char)value,
		(unsigned char)(value >> 8),
		(unsigned char)(value >> 16),
		(unsigned char)(value >> 24),
	};
	return Fnv(hash, bytes, 4);
}

// Feeds the length and the bytes, so that the stream stays unambiguous.
static uint64_t FnvBuf(uint64_t hash, const cmark_strbuf *buf) {
	hash = FnvU32(hash, (uint32_t)buf->size);
	return Fnv(hash, buf->ptr, (size_t)buf->size);
}

// Prints "<name> <first> <last>" for each run of values in [from, till)
// where the predicate holds.
static void PrintRuns(const char *name, int64_t from, int64_t till, int (*test)(int32_t)) {
	int64_t start = from;
	int in = 0;
	for (int64_t v = from; v <= till; ++v) {
		const int now = (v < till) && test((int32_t)v);
		if (now && !in) {
			start = v;
		} else if (!now && in) {
			printf("%s %lld %lld\n", name, (long long)start, (long long)(v - 1));
		}
		in = now;
	}
}

static const char *gCtypeName;
static CtypeFunction gCtype;

static int TestCtype(int32_t v) {
	return gCtype((char)(unsigned char)v) != 0;
}

static int TestSpace(int32_t v) {
	return cmark_utf8proc_is_space(v) != 0;
}

static int TestPunctuation(int32_t v) {
	return cmark_utf8proc_is_punctuation(v) != 0;
}

// The code point sweeps cover [kDomainFrom, kDomainTill) and these.
static const int64_t kDomainFrom = -1024;
static const int64_t kDomainTill = 0x110000 + 1024;
static const int32_t kExtras[] = {
	INT32_MIN,
	INT32_MIN + 1,
	INT32_MIN + 0x21,
	INT32_MIN + 0xA0,
	-0x110000,
	-0x10000,
	-0x10000 + 0x21,
	-0x10000 + 0x7E,
	-0x1001,
	-1025,
	0x110400,
	0x1FFFFF,
	0x200000,
	0x3FFFFFF,
	0x4000000,
	0x10000021,
	0x7FFFFFFE,
	INT32_MAX,
};
#define EXTRAS_COUNT (sizeof(kExtras) / sizeof(kExtras[0]))
#define BLOCK 4096

// The aligned block a value belongs to.
static int64_t BlockOf(int64_t v) {
	return v - (((v % BLOCK) + BLOCK) % BLOCK);
}

// The standard UTF-8 form of any value below 0x200000, surrogates included.
static bufsize_t Utf8(int32_t uc, unsigned char *dst) {
	if (uc < 0x80) {
		dst[0] = (unsigned char)uc;
		return 1;
	} else if (uc < 0x800) {
		dst[0] = (unsigned char)(0xC0 | (uc >> 6));
		dst[1] = (unsigned char)(0x80 | (uc & 0x3F));
		return 2;
	} else if (uc < 0x10000) {
		dst[0] = (unsigned char)(0xE0 | (uc >> 12));
		dst[1] = (unsigned char)(0x80 | ((uc >> 6) & 0x3F));
		dst[2] = (unsigned char)(0x80 | (uc & 0x3F));
		return 3;
	}
	dst[0] = (unsigned char)(0xF0 | (uc >> 18));
	dst[1] = (unsigned char)(0x80 | ((uc >> 12) & 0x3F));
	dst[2] = (unsigned char)(0x80 | ((uc >> 6) & 0x3F));
	dst[3] = (unsigned char)(0x80 | (uc & 0x3F));
	return 4;
}

// The bytes the byte string sweeps take in third and fourth place.
static const unsigned char kTailBytes[] = {
	0x00, 0x0A, 0x26, 0x41, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF,
	0xC0, 0xC2, 0xDF, 0xE0, 0xED, 0xEF, 0xF0, 0xF4, 0xF5, 0xF8, 0xFF,
};
#define TAIL_COUNT (sizeof(kTailBytes) / sizeof(kTailBytes[0]))

// Feeds what iterate, check and case_fold give for one byte string.
static uint64_t FnvBytes(
		uint64_t hash,
		const unsigned char *bytes,
		bufsize_t size,
		cmark_strbuf *out) {
	int32_t uc = 0;
	const int length = cmark_utf8proc_iterate(bytes, size, &uc);
	hash = FnvU32(hash, (uint32_t)length);
	hash = FnvU32(hash, (uint32_t)uc);
	cmark_strbuf_clear(out);
	cmark_utf8proc_check(out, bytes, size);
	hash = FnvBuf(hash, out);
	cmark_strbuf_clear(out);
	cmark_utf8proc_case_fold(out, bytes, size);
	return FnvBuf(hash, out);
}

static void Sweep(cmark_strbuf *out) {
	// The ASCII classes, for every byte.
	for (size_t i = 0; i != CTYPES_COUNT; ++i) {
		gCtypeName = kCtypes[i].name;
		gCtype = kCtypes[i].function;
		PrintRuns(gCtypeName, 0, 256, TestCtype);
	}

	// The Unicode classes, for every code point and some values around.
	PrintRuns("is_space", kDomainFrom, kDomainTill, TestSpace);
	for (size_t i = 0; i != EXTRAS_COUNT; ++i) {
		printf("is_space at %d %d\n", (int)kExtras[i], TestSpace(kExtras[i]));
	}
	PrintRuns("is_punctuation", kDomainFrom, kDomainTill, TestPunctuation);
	for (size_t i = 0; i != EXTRAS_COUNT; ++i) {
		printf(
			"is_punctuation at %d %d\n",
			(int)kExtras[i],
			TestPunctuation(kExtras[i]));
	}

	// encode_char: runs of the output length, then a digest of the outputs
	// of each aligned block of 4096 values.
	{
		int64_t start = kDomainFrom;
		bufsize_t last = -1;
		for (int64_t v = kDomainFrom; v <= kDomainTill; ++v) {
			bufsize_t now = -1;
			if (v < kDomainTill) {
				cmark_strbuf_clear(out);
				cmark_utf8proc_encode_char((int32_t)v, out);
				now = out->size;
			}
			if (now != last) {
				if (last >= 0) {
					printf(
						"encode_char length %lld %lld %d\n",
						(long long)start,
						(long long)(v - 1),
						(int)last);
				}
				start = v;
				last = now;
			}
		}
		uint64_t hash = kFnvOffset;
		for (int64_t v = kDomainFrom; v < kDomainTill; ++v) {
			cmark_strbuf_clear(out);
			cmark_utf8proc_encode_char((int32_t)v, out);
			hash = FnvBuf(hash, out);
			if (v + 1 == kDomainTill || BlockOf(v + 1) != BlockOf(v)) {
				printf(
					"encode_char fnv %lld %016llx\n",
					(long long)BlockOf(v),
					(unsigned long long)hash);
				hash = kFnvOffset;
			}
		}
		for (size_t i = 0; i != EXTRAS_COUNT; ++i) {
			cmark_strbuf_clear(out);
			cmark_utf8proc_encode_char(kExtras[i], out);
			printf("encode_char at %d ", (int)kExtras[i]);
			PrintHex(out->ptr, (size_t)out->size);
			putchar('\n');
		}
	}

	// case_fold of the UTF-8 form of every code point, surrogates included,
	// digested per aligned block of 4096 code points.
	{
		uint64_t hash = kFnvOffset;
		for (int32_t uc = 0; uc < 0x110000; ++uc) {
			unsigned char bytes[4];
			const bufsize_t size = Utf8(uc, bytes);
			cmark_strbuf_clear(out);
			cmark_utf8proc_case_fold(out, bytes, size);
			hash = FnvBuf(hash, out);
			if ((uc + 1) % BLOCK == 0) {
				printf(
					"case_fold fnv %d %016llx\n",
					(int)(uc + 1 - BLOCK),
					(unsigned long long)hash);
				hash = kFnvOffset;
			}
		}
	}

	// iterate, check and case_fold of short byte strings: every string of
	// one and two bytes, three bytes starting with a non-ASCII byte and four
	// bytes starting with 0xF0 or above, the third and fourth bytes taken
	// from kTailBytes. Digested per length and first byte.
	{
		uint64_t hash = kFnvOffset;
		for (int a = 0; a != 256; ++a) {
			const unsigned char bytes[1] = { (unsigned char)a };
			hash = FnvBytes(hash, bytes, 1, out);
		}
		printf("bytes 1 all %016llx\n", (unsigned long long)hash);
		for (int a = 0; a != 256; ++a) {
			hash = kFnvOffset;
			for (int b = 0; b != 256; ++b) {
				const unsigned char bytes[2] = {
					(unsigned char)a,
					(unsigned char)b,
				};
				hash = FnvBytes(hash, bytes, 2, out);
			}
			printf("bytes 2 %02x %016llx\n", a, (unsigned long long)hash);
		}
		for (int a = 0x80; a != 256; ++a) {
			hash = kFnvOffset;
			for (int b = 0; b != 256; ++b) {
				for (size_t c = 0; c != TAIL_COUNT; ++c) {
					const unsigned char bytes[3] = {
						(unsigned char)a,
						(unsigned char)b,
						kTailBytes[c],
					};
					hash = FnvBytes(hash, bytes, 3, out);
				}
			}
			printf("bytes 3 %02x %016llx\n", a, (unsigned long long)hash);
		}
		for (int a = 0xF0; a != 256; ++a) {
			hash = kFnvOffset;
			for (int b = 0; b != 256; ++b) {
				for (size_t c = 0; c != TAIL_COUNT; ++c) {
					for (size_t d = 0; d != TAIL_COUNT; ++d) {
						const unsigned char bytes[4] = {
							(unsigned char)a,
							(unsigned char)b,
							kTailBytes[c],
							kTailBytes[d],
						};
						hash = FnvBytes(hash, bytes, 4, out);
					}
				}
			}
			printf("bytes 4 %02x %016llx\n", a, (unsigned long long)hash);
		}
	}
}

int main(int argc, char *argv[]) {
	int sweep = 0;
#ifdef _WIN32
	_setmode(_fileno(stdin), _O_BINARY);
	_setmode(_fileno(stdout), _O_BINARY);
#endif
	for (int i = 1; i < argc; ++i) {
		if (!strcmp(argv[i], "--sweep")) {
			sweep = 1;
		} else {
			fprintf(stderr, "unknown argument %s\n", argv[i]);
			return 2;
		}
	}
	cmark_strbuf out;
	cmark_strbuf_init(cmark_get_default_mem_allocator(), &out, 0);
	if (sweep) {
		Sweep(&out);
	} else {
		Record record;
		while (ReadRecord(&record)) {
			Run(&record, &out);
			free(record.data);
		}
	}
	cmark_strbuf_free(&out);
	fflush(stdout);
	return 0;
}
