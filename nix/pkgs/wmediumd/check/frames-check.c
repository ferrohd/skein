// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Unit test of the lost records of Skein's wmediumd frame records (patch 0006, #362), linked with
 * the patched frames.o, run with a path for its readers' socket ("frames-check PATH"):
 * - a reader that falls behind is told, in the next record of each band, how many records of that
 *   band it lost, up to 2^32 - 1;
 * - once there is no reader, shut for reading, closed or unlinked, a reader that comes later is
 *   told of none on either band: it missed none itself.
 */
#include <endian.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "frames.h"

/* Records lost to the full queue of a reader that falls behind, of each band */
#define LOST_2_4 3
#define LOST_5 5
/* The most records sent to fill it: far more than a queue holds, net.unix.max_dgram_qlen + 1 */
#define FLOOD (1UL << 22)
#define MHZ_2_4 2412
#define MHZ_5 5180
/* frames.h's offsets of the lost records and of the frequency */
#define LOST_AT 20
#define FREQ_AT 24
#define RECORD (FRAMES_HEADER + FRAMES_ATTEMPT * FRAMES_MAX_ATTEMPTS + FRAMES_MAX_PREFIX)

static int checks, failures;

static void die(const char *what)
{
	perror(what);
	exit(2);
}

static void check(const char *what, unsigned long got, unsigned long expected)
{
	checks++;
	if (got != expected)
		failures++;
	printf("%s %s: %lu, expected %lu\n", got == expected ? "ok" : "FAIL", what, got, expected);
}

static void address(struct sockaddr_un *addr, const char *path)
{
	memset(addr, 0, sizeof(*addr));
	addr->sun_family = AF_UNIX;
	memcpy(addr->sun_path, path, strlen(path) + 1);
}

/* A reader bound at path, which replaces an earlier one's file. */
static int reader(const char *path)
{
	struct sockaddr_un addr;
	int sock = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0);

	if (sock < 0)
		die("socket");
	if (unlink(path) < 0 && errno != ENOENT)
		die("unlink");
	address(&addr, path);
	if (bind(sock, (struct sockaddr *)&addr, sizeof(addr)) < 0)
		die("bind");
	return sock;
}

/* Records of n beacons on freq. */
static void report(struct frames *frames, uint32_t freq, int n)
{
	static const uint8_t transmitter[6] = { 0x02, 0x73, 0x00, 0x01, 0x00, 0x24 };
	static const uint8_t beacon[24] = { 0x80 };
	const struct frame_attempt attempt = { .idx = 0, .tries = 1, .txtime = 44 };
	const struct timespec start = { 0 };
	int i;

	for (i = 0; i < n; i++)
		frames_report(frames, &start, 300, freq, 0, 0, transmitter, beacon,
			      sizeof(beacon), &attempt, 1);
}

static uint32_t field(const uint8_t *record, size_t at)
{
	uint32_t v;

	memcpy(&v, record + at, sizeof(v));
	return le32toh(v);
}

/* Reads the next record queued at sock into record: its length, 0 if there is none. */
static ssize_t receive(int sock, uint8_t *record)
{
	ssize_t len = recv(sock, record, RECORD, MSG_DONTWAIT);

	if (len < 0) {
		if (errno != EAGAIN && errno != EWOULDBLOCK)
			die("recv");
		return 0;
	}
	if (len < FRAMES_HEADER || memcmp(record, FRAMES_MAGIC, 4) != 0) {
		fprintf(stderr, "a %zd-byte datagram that is no record\n", len);
		exit(2);
	}
	return len;
}

/* Reads the records queued at sock: how many of each band. */
static void drain(int sock, unsigned long got[2])
{
	uint8_t record[RECORD];

	got[0] = got[1] = 0;
	while (receive(sock, record) > 0)
		got[field(record, FREQ_AT) < 3000 ? 0 : 1]++;
}

/* The lost records that the next record on freq says, which sock alone receives. */
static unsigned long next_lost(struct frames *frames, int sock, uint32_t freq)
{
	uint8_t record[RECORD];

	report(frames, freq, 1);
	if (receive(sock, record) == 0 || field(record, FREQ_AT) != freq) {
		fprintf(stderr, "no record on %u MHz\n", (unsigned int)freq);
		exit(2);
	}
	return field(record, LOST_AT);
}

/* The errno of a send to path now, as wmediumd's next record gets it; 0 if it is sent. */
static unsigned long refused(const char *path)
{
	struct sockaddr_un addr;
	int sock = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0);
	int error = 0;

	if (sock < 0)
		die("socket");
	address(&addr, path);
	if (sendto(sock, "", 0, MSG_DONTWAIT | MSG_NOSIGNAL, (struct sockaddr *)&addr,
		   sizeof(addr)) < 0)
		error = errno;
	close(sock);
	return (unsigned long)error;
}

/* wmediumd's records to a reader at path that falls behind on both bands: beacons on 2.4 GHz
 * until LOST_2_4 are lost, sent says how many, then LOST_5 on 5 GHz. The reader. */
static int behind(struct frames *frames, const char *path, unsigned long *sent)
{
	int sock = reader(path);

	frames_init(frames);
	if (frames_open(frames, path) < 0)
		die("frames_open");
	/* The count only says when to stop; what a record says is checked against what is read. */
	for (*sent = 0; frames->lost[0] < LOST_2_4; (*sent)++) {
		if (*sent == FLOOD) {
			fprintf(stderr, "%lu records sent, %u lost\n", *sent,
				(unsigned int)frames->lost[0]);
			exit(2);
		}
		report(frames, MHZ_2_4, 1);
	}
	report(frames, MHZ_5, LOST_5);
	return sock;
}

static void a_reader_that_falls_behind_is_told_what_it_lost_on_each_band(const char *path)
{
	struct frames frames;
	unsigned long sent, got[2];
	int sock = behind(&frames, path, &sent);

	drain(sock, got);
	check("behind: the next 2.4 GHz record's lost", next_lost(&frames, sock, MHZ_2_4),
	      sent - got[0]);
	check("behind: the next 5 GHz record's lost", next_lost(&frames, sock, MHZ_5),
	      LOST_5 - got[1]);
	check("behind: the 2.4 GHz record after that", next_lost(&frames, sock, MHZ_2_4), 0);
	close(sock);
}

static void the_lost_records_count_up_to_2_to_the_32_minus_1(const char *path)
{
	struct frames frames;
	unsigned long sent, got[2];
	int sock = behind(&frames, path, &sent);

	/* 2^32 - 3 lost so far, set here: as many sends would take half an hour. Then 4 more. */
	frames.lost[0] = UINT32_MAX - 2;
	report(&frames, MHZ_2_4, 4);
	drain(sock, got);
	check("saturated: the next 2.4 GHz record's lost", next_lost(&frames, sock, MHZ_2_4),
	      UINT32_MAX);
	close(sock);
}

enum gone { SHUT, CLOSED, UNLINKED };

/* Each way a reader goes, the errno of a record sent then, and the band of the one sent. */
static const struct {
	const char *name;
	unsigned long error;
	const char *error_name;
	uint32_t freq;
} ways[] = {
	[SHUT] = { "shut for reading", EPIPE, "EPIPE", MHZ_2_4 },
	[CLOSED] = { "closed", ECONNREFUSED, "ECONNREFUSED", MHZ_5 },
	[UNLINKED] = { "unlinked", ENOENT, "ENOENT", MHZ_2_4 },
};

static void a_later_reader_is_told_only_what_it_missed_itself(const char *path, enum gone way)
{
	struct frames frames;
	char what[96];
	unsigned long sent;
	int sock = behind(&frames, path, &sent);
	int later;

	switch (way) {
	case SHUT:
		if (shutdown(sock, SHUT_RD) < 0)
			die("shutdown");
		break;
	case CLOSED:
		close(sock);
		break;
	case UNLINKED:
		if (unlink(path) < 0)
			die("unlink");
		break;
	}
	snprintf(what, sizeof(what), "%s: the errno of a record, %s", ways[way].name,
		 ways[way].error_name);
	check(what, refused(path), ways[way].error);
	report(&frames, ways[way].freq, 1);
	later = reader(path);
	if (way != CLOSED)
		close(sock);
	snprintf(what, sizeof(what), "%s: a later reader's first 2.4 GHz record's lost",
		 ways[way].name);
	check(what, next_lost(&frames, later, MHZ_2_4), 0);
	snprintf(what, sizeof(what), "%s: a later reader's first 5 GHz record's lost",
		 ways[way].name);
	check(what, next_lost(&frames, later, MHZ_5), 0);
	close(later);
}

int main(int argc, char *argv[])
{
	enum gone way;

	if (argc != 2 || strlen(argv[1]) >= sizeof(((struct sockaddr_un *)0)->sun_path)) {
		fprintf(stderr, "usage: %s PATH, a socket's path of at most 107 bytes\n", argv[0]);
		return 2;
	}
	a_reader_that_falls_behind_is_told_what_it_lost_on_each_band(argv[1]);
	the_lost_records_count_up_to_2_to_the_32_minus_1(argv[1]);
	for (way = SHUT; way <= UNLINKED; way++)
		a_later_reader_is_told_only_what_it_missed_itself(argv[1], way);
	if (unlink(argv[1]) < 0)
		die("unlink");
	printf("frames-check: %d checks, %d failures\n", checks, failures);
	return failures ? 1 : 0;
}
