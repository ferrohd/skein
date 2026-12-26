// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Unit test of Skein's wmediumd medium (patches 0008-0010, #408), linked with the patched medium.o,
 * rates.o and per.o, on hand-made stations and frames with a clock of its own and a link that is cut or not:
 * - a try takes the medium for its DIFS and TXTIME, a failed one for its ACK timeout too, and a
 *   frame's retries at one rate wait half the contention window, doubling, as wmediumd charged
 *   them before;
 * - a retry's backoff is its sender's own: another station's try goes out meanwhile;
 * - each try is decided when it starts: a frame queued while its link is cut gets through once the
 *   link is back, and so does a retry;
 * - of the tries waiting for the medium, the one ready first goes first, then the higher access
 *   category, then the frame queued first; another medium is not waited for;
 * - a frame to a group, or without an ACK, goes out once; a frame without a rate ends without the
 *   air; one draw per frame with a fixed error probability;
 * - a station keeps a queue per destination: a dead destination's frame doesn't hold the station's
 *   frames to others, which go out in its backoff, and a destination's frames keep their order; group
 *   frames have a queue of their own, and so does each receiver of no configuration; a queue goes
 *   once it holds no frame; at once, the frame queued first;
 * - once a frame's last try ended, its access category backs off, half its smallest window, before
 *   its next frame to any destination, so another station's frame queued meanwhile goes first; a
 *   frame queued once the backoff is over goes at once; the backoff is charged to nothing, and a
 *   frame that never took the air leaves none.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "wmediumd.h"

/* medium.c's, as wmediumd charged them before patch 0008 */
#define SLOT 9
#define SIFS 16
#define DIFS (2 * SLOT + SIFS)
#define MHZ 5180
/* 5 GHz legacy rate indices: 54 and 6 Mb/s */
#define FAST 7
#define SLOW 0
#define LEN 100
/* An access category's backoff after a frame: half its smallest window (patch 0010): BE's 15, VO's 3. */
#define BACKOFF_BE ((15 * SLOT) / 2)
#define BACKOFF_VO ((3 * SLOT) / 2)

static int checks, failures;

/* per.o logs through wmediumd from its PER-file reader, which this test does not call. */
int w_flogf(struct wmediumd *ctx, u8 level, FILE *stream, const char *format, ...)
{
	(void)ctx;
	(void)level;
	(void)stream;
	(void)format;
	return 0;
}

static void check(const char *what, long got, long expected)
{
	checks++;
	if (got != expected)
		failures++;
	printf("%s %s: %ld, expected %ld\n", got == expected ? "ok" : "FAIL", what, got, expected);
}

/* The test's clock [us], and its stations. */
static long now_us;
static struct list_head stations;
static struct station sta[4];
static struct medium medium;

/* The link from station a to b is cut from cut_from[a][b] until cut_until[a][b] [us]. */
static long cut_from[4][4], cut_until[4][4];
/* The draws so far, and what each draw returns. */
static int draws;
static double draw_value = 0.5;

/* The frames that ended, in order, each with its end [us]. */
#define ENDED_MAX 32
static struct frame *ended[ENDED_MAX];
static long ended_at[ENDED_MAX];
static int n_ended;

static struct timespec at(long us)
{
	return (struct timespec) { .tv_sec = us / 1000000, .tv_nsec = (us % 1000000) * 1000 };
}

static long us_of(const struct timespec *t)
{
	return t->tv_sec * 1000000 + t->tv_nsec / 1000;
}

static void link_of(void *ctx, struct frame *frame, const struct tx_rate *rate,
		    double *error_prob, int *signal)
{
	(void)ctx;
	(void)rate;
	int a = frame->sender->index;
	int b = frame->receiver ? frame->receiver->index : a;
	bool cut = cut_from[a][b] <= now_us && now_us < cut_until[a][b];

	*error_prob = cut ? 1.0 : 0.0;
	*signal = cut ? -100 : -60;
}

static double draw(void *ctx)
{
	(void)ctx;
	draws++;
	return draw_value;
}

static void done(void *ctx, struct frame *frame)
{
	(void)ctx;
	if (n_ended < ENDED_MAX) {
		ended[n_ended] = frame;
		ended_at[n_ended++] = us_of(&frame->expires);
	}
}

static struct medium_ops ops = {
	.link = link_of,
	.draw = draw,
	.done = done,
};

/* Runs the medium at each time it is due, until until [us]. */
static void run_until(long until)
{
	struct timespec next, now;

	for (;;) {
		now = at(now_us);
		if (!medium_run(&medium, &ops, &now, &next) || us_of(&next) > until)
			break;
		now_us = us_of(&next);
	}
	now_us = until;
	now = at(now_us);
	medium_run(&medium, &ops, &now, &next);
}

static void reset(void)
{
	int i;

	for (i = 0; i < n_ended; i++)
		free(ended[i]);
	n_ended = 0;
	medium_free(&medium);
	INIT_LIST_HEAD(&stations);
	memset(sta, 0, sizeof(sta));
	for (i = 0; i < 4; i++) {
		sta[i].index = i;
		sta[i].medium_id = 1;
		station_init_queues(&sta[i]);
		list_add_tail(&sta[i].list, &stations);
	}
	medium_init(&medium, &stations);
	memset(cut_from, 0, sizeof(cut_from));
	memset(cut_until, 0, sizeof(cut_until));
	now_us = 0;
	draws = 0;
	draw_value = 0.5;
	ops.draw_once = false;
}

/* A frame from station a to b (-1: a group), at rates[i] tried counts[i] times. Station b's address is
 * the locally administered unicast 02:00:00:00:00:b, a group's the broadcast address. */
static struct frame *frame(int a, int b, int n, const int *rates, const int *counts)
{
	struct frame *f = calloc(1, sizeof(*f) + LEN);
	struct ieee80211_hdr *hdr = (void *)f->data;
	int i;

	f->data_len = LEN;
	f->freq = MHZ;
	f->sender = &sta[a];
	f->receiver = b < 0 ? NULL : &sta[b];
	if (b < 0) {
		memset(hdr->addr1, 0xff, ETH_ALEN);
	} else {
		memset(hdr->addr1, 0, ETH_ALEN);
		hdr->addr1[0] = 0x02;
		hdr->addr1[5] = (u8)b;
	}
	f->tx_rates_count = IEEE80211_TX_MAX_RATES;
	for (i = 0; i < IEEE80211_TX_MAX_RATES; i++) {
		f->tx_rates[i].idx = i < n ? rates[i] : -1;
		f->tx_rates[i].count = i < n ? counts[i] : -1;
	}
	return f;
}

/* Queues f in ac at the test's time; to a group if its receiver address is one, as wmediumd queues it. */
static void queue(struct frame *f, int ac, bool noack)
{
	struct timespec now = at(now_us);
	const struct ieee80211_hdr *hdr = (const void *)f->data;

	medium_queue(&medium, f->sender, f, ac, noack, hdr->addr1[0] & 1, &now);
}

/* f, to a receiver of no configuration at address 02:00:00:00:00:last. */
static struct frame *to_unknown(struct frame *f, u8 last)
{
	struct ieee80211_hdr *hdr = (void *)f->data;

	f->receiver = NULL;
	hdr->addr1[5] = last;
	return f;
}

static int txtime(int idx)
{
	struct tx_rate rate;

	tx_rate_decode(idx, 0, MHZ, &rate);
	return tx_rate_duration(&rate, LEN, MHZ);
}

static int ack_timeout(void)
{
	struct tx_rate rate;

	tx_rate_ofdm_6(MHZ, &rate);
	return tx_rate_duration(&rate, 14, MHZ) + SIFS;
}

/* The index of f among the frames that ended; -1 if it didn't. */
static int ended_index(const struct frame *f)
{
	int i;

	for (i = 0; i < n_ended; i++)
		if (ended[i] == f)
			return i;
	return -1;
}

static long end_of(const struct frame *f)
{
	int i = ended_index(f);

	return i < 0 ? -1 : ended_at[i];
}

static void a_try_on_a_good_link_takes_difs_and_txtime(void)
{
	static const int rates[] = { FAST }, counts[] = { 4 };
	struct frame *f;

	reset();
	f = frame(0, 1, 1, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	run_until(10000);
	check("good link: ends after DIFS and TXTIME", end_of(f), DIFS + txtime(FAST));
	check("good link: acked", !!(f->flags & HWSIM_TX_STAT_ACK), 1);
	check("good link: one try reported", f->tx_rates[0].count, 1);
	check("good link: the record's tries", f->attempts[0].tries, 1);
	check("good link: started at 0", us_of(&f->start), 0);
	check("good link: charged", f->duration, DIFS + txtime(FAST));
}

static void a_dead_link_charges_the_whole_retry_chain(void)
{
	static const int rates[] = { FAST, SLOW }, counts[] = { 3, 2 };
	struct frame *f;
	int fail_fast = DIFS + txtime(FAST) + ack_timeout();
	int fail_slow = DIFS + txtime(SLOW) + ack_timeout();
	/* the backoffs before the 2nd and 3rd try at FAST, none at SLOW's 1st, then its 2nd */
	int chain = 3 * fail_fast + 2 * fail_slow + (15 * SLOT) / 2 + (31 * SLOT) / 2 +
		    (63 * SLOT) / 2;

	reset();
	cut_until[0][1] = 1000000;
	f = frame(0, 1, 2, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	run_until(100000);
	check("dead link: charged the chain", f->duration, chain);
	check("dead link: ends after the chain, alone on the medium", end_of(f), chain);
	check("dead link: not acked", !!(f->flags & HWSIM_TX_STAT_ACK), 0);
	check("dead link: rates kept", f->tx_rates[1].count, 2);
	check("dead link: rates in the record", f->n_attempts, 2);
	check("dead link: tries at the first rate", f->attempts[0].tries, 3);
	check("dead link: tries at the second rate", f->attempts[1].tries, 2);
}

static void a_retrys_backoff_is_its_senders_own(void)
{
	static const int rates[] = { FAST }, counts[] = { 3 };
	struct frame *dead, *other;
	int fail = DIFS + txtime(FAST) + ack_timeout();
	int ok = DIFS + txtime(FAST);
	long first_end = fail, other_end = first_end + ok;

	reset();
	cut_until[0][1] = 1000000;
	dead = frame(0, 1, 1, rates, counts);
	queue(dead, IEEE80211_AC_BE, false);
	now_us = 1;
	other = frame(2, 3, 1, rates, counts);
	queue(other, IEEE80211_AC_BE, false);
	run_until(100000);
	/* the other station's try goes out in the dead link's first backoff */
	check("backoff: the other try ends after the dead link's first", end_of(other), other_end);
	/* the second try was ready at first_end + 67 us, but the medium was busy until other_end */
	check("backoff: the dead link's frame ends after its retries",
	      end_of(dead), other_end + fail + (31 * SLOT) / 2 + fail);
	check("backoff: what the dead link is charged is its own", dead->duration,
	      3 * fail + (15 * SLOT) / 2 + (31 * SLOT) / 2);
}

static void each_try_is_decided_when_it_starts(void)
{
	static const int rates[] = { FAST }, counts[] = { 3 };
	struct frame *f, *g;
	int fail = DIFS + txtime(FAST) + ack_timeout();
	int ok = DIFS + txtime(FAST);

	reset();
	/* cut for the first try only: back during its backoff */
	cut_until[0][1] = fail + 10;
	f = frame(0, 1, 1, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	run_until(100000);
	check("decided at the try: the retry gets through", !!(f->flags & HWSIM_TX_STAT_ACK), 1);
	check("decided at the try: two tries reported", f->tx_rates[0].count, 2);
	check("decided at the try: ends after the retry", end_of(f), fail + (15 * SLOT) / 2 + ok);

	reset();
	/* two frames queued while the link is cut, which comes back during the first's tries */
	cut_until[0][1] = 2 * fail;
	f = frame(0, 1, 1, rates, counts);
	g = frame(0, 1, 1, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	queue(g, IEEE80211_AC_BE, false);
	run_until(100000);
	check("decided at the try: the first, its third try through",
	      f->tx_rates[0].count, 3);
	check("decided at the try: the second, queued while cut, through at once",
	      g->tx_rates[0].count, 1);
	check("decided at the try: the second starts a backoff after the first ends", us_of(&g->start),
	      end_of(f) + BACKOFF_BE);
}

static void the_try_ready_first_goes_first(void)
{
	static const int rates[] = { FAST }, counts[] = { 1 };
	struct frame *busy, *early, *late, *vo, *be, *first, *second;
	int ok = DIFS + txtime(FAST);

	reset();
	busy = frame(0, 1, 1, rates, counts);
	queue(busy, IEEE80211_AC_BE, false);
	now_us = 5;
	late = frame(2, 3, 1, rates, counts);
	now_us = 2;
	early = frame(3, 2, 1, rates, counts);
	queue(early, IEEE80211_AC_BE, false);
	now_us = 5;
	queue(late, IEEE80211_AC_BE, false);
	run_until(100000);
	check("ready first: the earlier goes first", end_of(early), 2 * ok);
	check("ready first: then the later", end_of(late), 3 * ok);

	/* a retry queued first but ready after a first try queued later: the latter goes first */
	{
		static const int slow[] = { SLOW }, three[] = { 3 };
		struct frame *retried, *fresh, *hold;
		int fail = DIFS + txtime(FAST) + ack_timeout();
		long held = fail + 1 + DIFS + txtime(SLOW);

		reset();
		cut_until[0][1] = 1000000;
		retried = frame(0, 1, 1, rates, three);
		queue(retried, IEEE80211_AC_BE, false);
		run_until(fail + 1);
		hold = frame(2, 3, 1, slow, counts);
		queue(hold, IEEE80211_AC_BE, false);
		now_us = fail + 5;
		fresh = frame(3, 2, 1, rates, counts);
		queue(fresh, IEEE80211_AC_BE, false);
		run_until(100000);
		check("ready first: the medium held past both", end_of(hold), held);
		check("ready first: the later queued, ready first, goes first", end_of(fresh), held + ok);
		check("ready first: the retry's frame started before both", us_of(&retried->start), 0);
		check("ready first: the retry after it", end_of(retried),
		      held + ok + fail + (31 * SLOT) / 2 + fail);
	}

	reset();
	be = frame(0, 1, 1, rates, counts);
	vo = frame(2, 3, 1, rates, counts);
	queue(be, IEEE80211_AC_BE, false);
	queue(vo, IEEE80211_AC_VO, false);
	run_until(100000);
	check("ready at once: the higher access category first", end_of(vo), ok);
	check("ready at once: then the lower", end_of(be), 2 * ok);

	reset();
	first = frame(2, 3, 1, rates, counts);
	second = frame(0, 1, 1, rates, counts);
	queue(first, IEEE80211_AC_BE, false);
	queue(second, IEEE80211_AC_BE, false);
	run_until(100000);
	check("one category at once: the frame queued first", end_of(first), ok);
	check("one category at once: then the next", end_of(second), 2 * ok);
}

static void another_medium_is_not_waited_for(void)
{
	static const int rates[] = { FAST }, counts[] = { 4 };
	struct frame *dead, *other;

	reset();
	sta[2].medium_id = 2;
	sta[3].medium_id = 2;
	cut_until[0][1] = 1000000;
	dead = frame(0, 1, 1, rates, counts);
	other = frame(2, 3, 1, rates, counts);
	queue(dead, IEEE80211_AC_BE, false);
	queue(other, IEEE80211_AC_BE, false);
	run_until(100000);
	check("another medium: through at once", end_of(other), DIFS + txtime(FAST));
}

static void a_frame_to_a_group_or_without_an_ack_goes_out_once(void)
{
	static const int rates[] = { FAST }, counts[] = { 4 };
	struct frame *group, *noack;

	reset();
	/* a group frame's link, the test's sender to itself: lost at every receiver, still acked */
	cut_until[0][0] = 1000000;
	group = frame(0, -1, 1, rates, counts);
	queue(group, IEEE80211_AC_BE, false);
	run_until(100000);
	check("group: acked", !!(group->flags & HWSIM_TX_STAT_ACK), 1);
	check("group: one try, no ACK", end_of(group), DIFS + txtime(FAST));

	reset();
	cut_until[0][1] = 1000000;
	noack = frame(0, 1, 1, rates, counts);
	queue(noack, IEEE80211_AC_BE, true);
	run_until(100000);
	check("no ACK: lost on a cut link", !!(noack->flags & HWSIM_TX_STAT_ACK), 0);
	check("no ACK: one try, no ACK timeout", end_of(noack), DIFS + txtime(FAST));
	check("no ACK: one try in the record", noack->attempts[0].tries, 1);
}

static void a_frame_without_a_rate_ends_without_the_air(void)
{
	static const int rates[] = { FAST }, counts[] = { 1 };
	struct frame *none, *f;

	reset();
	none = frame(0, 1, 0, rates, counts);
	f = frame(2, 3, 1, rates, counts);
	queue(none, IEEE80211_AC_BE, false);
	queue(f, IEEE80211_AC_BE, false);
	run_until(100000);
	check("no rate: ends at once", end_of(none), 0);
	check("no rate: charged nothing", none->duration, 0);
	check("no rate: no attempt", none->n_attempts, 0);
	check("no rate: the medium stays free", end_of(f), DIFS + txtime(FAST));
}

static void a_fixed_error_probability_draws_once_a_frame(void)
{
	static const int rates[] = { FAST }, counts[] = { 3 };
	struct frame *f;

	reset();
	cut_until[0][1] = 1000000;
	ops.draw_once = true;
	f = frame(0, 1, 1, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	run_until(100000);
	check("draw once: one draw for three tries", draws, 1);

	reset();
	cut_until[0][1] = 1000000;
	f = frame(0, 1, 1, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	run_until(100000);
	check("draw each: a draw a try", draws, 3);
}

static void the_medium_says_when_it_is_next_due(void)
{
	static const int rates[] = { FAST }, counts[] = { 1 };
	struct timespec now = at(0), next;
	struct frame *f;

	reset();
	check("nothing queued: nothing due", medium_run(&medium, &ops, &now, &next), 0);
	f = frame(0, 1, 1, rates, counts);
	queue(f, IEEE80211_AC_BE, false);
	check("a frame queued: due", medium_run(&medium, &ops, &now, &next), 1);
	check("a frame queued: due at its end", us_of(&next), DIFS + txtime(FAST));
	run_until(100000);
	check("ended", ended_index(f), 0);
}

static void a_dead_destination_does_not_hold_the_senders_others(void)
{
	static const int rates[] = { FAST }, three[] = { 3 }, once[] = { 1 };
	struct frame *dead, *live;
	int fail = DIFS + txtime(FAST) + ack_timeout();
	int ok = DIFS + txtime(FAST);

	reset();
	cut_until[0][1] = 1000000;
	dead = frame(0, 1, 1, rates, three);
	live = frame(0, 2, 1, rates, once);
	queue(dead, IEEE80211_AC_BE, false);
	queue(live, IEEE80211_AC_BE, false);
	run_until(100000);
	check("destinations: the live one's frame goes out in the dead one's first backoff", end_of(live),
	      fail + ok);
	/* the dead one's second try was ready at fail + 67 us, but the medium was busy until fail + ok */
	check("destinations: the dead one's frame ends after its retries", end_of(dead),
	      fail + ok + fail + (31 * SLOT) / 2 + fail);
	check("destinations: what the dead one's frame is charged is its own", dead->duration,
	      3 * fail + (15 * SLOT) / 2 + (31 * SLOT) / 2);
	check("destinations: no queue left once their frames ended",
	      list_empty(&sta[0].queues[IEEE80211_AC_BE].dqueues), 1);
}

static void a_destinations_frames_keep_their_order(void)
{
	static const int rates[] = { FAST }, three[] = { 3 }, once[] = { 1 };
	struct frame *first, *other, *second;
	int fail = DIFS + txtime(FAST) + ack_timeout();
	int ok = DIFS + txtime(FAST);
	long first_end = fail + ok + fail + (31 * SLOT) / 2 + ok;

	reset();
	/* the first frame's first two tries fail: the second one starts at fail + ok, after the other's */
	cut_until[0][1] = fail + ok + 1;
	first = frame(0, 1, 1, rates, three);
	other = frame(0, 2, 1, rates, once);
	second = frame(0, 1, 1, rates, once);
	queue(first, IEEE80211_AC_BE, false);
	queue(other, IEEE80211_AC_BE, false);
	queue(second, IEEE80211_AC_BE, false);
	run_until(100000);
	check("one destination: another's frame goes out in its first backoff", end_of(other), fail + ok);
	check("one destination: the first through at its third try", end_of(first), first_end);
	check("one destination: the second, behind it, starts a backoff after it ends", us_of(&second->start),
	      first_end + BACKOFF_BE);
	check("one destination: in the order queued", ended_index(second), ended_index(first) + 1);
}

static void a_group_frame_has_a_queue_of_its_own(void)
{
	static const int rates[] = { FAST }, three[] = { 3 }, once[] = { 1 };
	struct frame *dead, *group;
	int fail = DIFS + txtime(FAST) + ack_timeout();
	int ok = DIFS + txtime(FAST);

	reset();
	cut_until[0][1] = 1000000;
	dead = frame(0, 1, 1, rates, three);
	group = frame(0, -1, 1, rates, once);
	queue(dead, IEEE80211_AC_BE, false);
	queue(group, IEEE80211_AC_BE, false);
	run_until(100000);
	check("group queue: the group frame goes out in the dead one's first backoff", end_of(group), fail + ok);
}

static void each_receiver_of_no_configuration_has_a_queue(void)
{
	static const int rates[] = { FAST }, three[] = { 3 }, once[] = { 1 };
	struct frame *a, *b;
	int fail = DIFS + txtime(FAST) + ack_timeout();
	int ok = DIFS + txtime(FAST);

	reset();
	/* such a frame's link, the test's sender to itself: cut for the first try only */
	cut_until[0][0] = fail;
	a = to_unknown(frame(0, 1, 1, rates, three), 0x42);
	b = to_unknown(frame(0, 1, 1, rates, once), 0x46);
	queue(a, IEEE80211_AC_BE, false);
	queue(b, IEEE80211_AC_BE, false);
	run_until(100000);
	check("unknown receivers: the other's frame goes out in the first's backoff", end_of(b), fail + ok);
	check("unknown receivers: the first's retry after it", end_of(a), fail + 2 * ok);
}

static void destinations_at_once_go_in_the_order_queued(void)
{
	static const int rates[] = { FAST }, once[] = { 1 };
	struct frame *first, *second;
	int ok = DIFS + txtime(FAST);

	reset();
	first = frame(0, 2, 1, rates, once);
	second = frame(0, 1, 1, rates, once);
	queue(first, IEEE80211_AC_BE, false);
	queue(second, IEEE80211_AC_BE, false);
	run_until(100000);
	check("destinations at once: the frame queued first", end_of(first), ok);
	check("destinations at once: then the next, a backoff after", end_of(second), 2 * ok + BACKOFF_BE);
}

static void a_stations_next_frame_waits_its_backoff(void)
{
	static const int rates[] = { FAST }, once[] = { 1 };
	struct frame *first, *second, *other, *late, *during, *vo1, *vo2, *none;
	int ok = DIFS + txtime(FAST);
	/* after the backoffs that follow the first frame and the one queued during the first's */
	long late_at = 2 * (ok + BACKOFF_BE) + 100;

	/* a backlog of two frames, and another station's frame queued during the first: it goes before the second */
	reset();
	first = frame(0, 1, 1, rates, once);
	second = frame(0, 1, 1, rates, once);
	queue(first, IEEE80211_AC_BE, false);
	queue(second, IEEE80211_AC_BE, false);
	now_us = 1;
	other = frame(2, 3, 1, rates, once);
	queue(other, IEEE80211_AC_BE, false);
	run_until(100000);
	check("backoff: another station's frame queued meanwhile goes first", end_of(other), 2 * ok);
	/* ready a backoff after the first ended, ok + 67 us, but the medium was busy until 2 * ok */
	check("backoff: the backlog's second after it", end_of(second), 3 * ok);
	check("backoff: charged to nothing", second->duration, ok);

	/* a frame queued during the backoff waits for its end; one queued after it goes at once */
	reset();
	first = frame(0, 1, 1, rates, once);
	queue(first, IEEE80211_AC_BE, false);
	run_until(ok + 10);
	during = frame(0, 2, 1, rates, once);
	queue(during, IEEE80211_AC_BE, false);
	run_until(late_at);
	late = frame(0, 1, 1, rates, once);
	queue(late, IEEE80211_AC_BE, false);
	run_until(100000);
	check("backoff: a frame queued during it, to another destination, waits for its end", us_of(&during->start),
	      ok + BACKOFF_BE);
	check("backoff: a frame queued once it is over goes at once", us_of(&late->start), late_at);

	/* each access category its own window */
	reset();
	vo1 = frame(0, 1, 1, rates, once);
	vo2 = frame(0, 1, 1, rates, once);
	queue(vo1, IEEE80211_AC_VO, false);
	queue(vo2, IEEE80211_AC_VO, false);
	run_until(100000);
	check("backoff: VO's after a VO frame, half its window", us_of(&vo2->start), ok + BACKOFF_VO);

	/* a frame without a rate never took the air */
	reset();
	none = frame(0, 1, 0, rates, once);
	first = frame(0, 2, 1, rates, once);
	queue(none, IEEE80211_AC_BE, false);
	queue(first, IEEE80211_AC_BE, false);
	run_until(100000);
	check("backoff: none after a frame that never took the air", us_of(&first->start), 0);
}

int main(void)
{
	a_try_on_a_good_link_takes_difs_and_txtime();
	a_dead_link_charges_the_whole_retry_chain();
	a_retrys_backoff_is_its_senders_own();
	each_try_is_decided_when_it_starts();
	the_try_ready_first_goes_first();
	another_medium_is_not_waited_for();
	a_frame_to_a_group_or_without_an_ack_goes_out_once();
	a_frame_without_a_rate_ends_without_the_air();
	a_fixed_error_probability_draws_once_a_frame();
	the_medium_says_when_it_is_next_due();
	a_dead_destination_does_not_hold_the_senders_others();
	a_destinations_frames_keep_their_order();
	a_group_frame_has_a_queue_of_its_own();
	each_receiver_of_no_configuration_has_a_queue();
	destinations_at_once_go_in_the_order_queued();
	a_stations_next_frame_waits_its_backoff();
	reset();
	printf("medium-check: %d checks, %d failures\n", checks, failures);
	return failures ? 1 : 0;
}
