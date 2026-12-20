// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Unit test of Skein's wmediumd rate model (S2.19, ADR-087), linked with the patched rates.o and
 * per.o: reads cases from stdin, one per line "idx flags freq len snr", and prints for each
 * "valid duration rx_index error_prob" ("0" alone for a rate 802.11 does not define). check.py
 * compares the output with the vectors of tools/wifi-rates-reference.
 */
#include <stdarg.h>
#include <stdio.h>
#include <time.h>

#include "wmediumd.h"

/* per.o logs through wmediumd from its PER-file reader, which this test does not call. */
int w_flogf(struct wmediumd *ctx, u8 level, FILE *stream, const char *format, ...)
{
	(void)ctx;
	(void)level;
	(void)stream;
	(void)format;
	return 0;
}

int main(void)
{
	int idx, len;
	unsigned int flags, freq;
	double snr;
	struct tx_rate rate;

	while (scanf("%d %u %u %d %lf", &idx, &flags, &freq, &len, &snr) == 5) {
		if (!tx_rate_decode(idx, flags, freq, &rate)) {
			printf("0\n");
			continue;
		}
		printf("1 %d %d %.17g\n", tx_rate_duration(&rate, len, freq),
		       tx_rate_rx_index(&rate, freq), tx_rate_error_prob(&rate, snr, len));
	}
	return 0;
}
