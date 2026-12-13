/* TaperBench's shim over libburn: audio CD writing disc-at-once, with the
 * few calls TaperBench needs, in plain C types so that the Rust side needs
 * no copy of libburn's structures.
 *
 * Copyright (C) TaperBench contributors. GPL-3.0-or-later.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <pthread.h>

#include "libburn.h"

static pthread_mutex_t tt_lock = PTHREAD_MUTEX_INITIALIZER;
static int tt_ready = 0;

/* Starts libburn once. Its messages are queued, not printed. */
int tt_init(void)
{
	pthread_mutex_lock(&tt_lock);
	if (!tt_ready) {
		tt_ready = burn_initialize();
		if (tt_ready)
			burn_msgs_set_severities("ALL", "NEVER", "libburn: ");
	}
	pthread_mutex_unlock(&tt_lock);
	return tt_ready;
}

/* The most serious queued libburn messages (SORRY and worse), joined
 * into `err`. */
static void tt_messages(char *err, int errlen)
{
	char text[BURN_MSGS_MESSAGE_LEN], sev[80];
	int code, os_errno;
	if (errlen <= 0)
		return;
	err[0] = 0;
	while (burn_msgs_obtain("SORRY", &code, text, &os_errno, sev) == 1) {
		size_t have = strlen(err);
		if (have + strlen(text) + 3 >= (size_t) errlen)
			break;
		if (have)
			strcat(err, "; ");
		strcat(err, text);
	}
}

/* Lists the writers: "address\tvendor product\n" for each, into `buf`.
 * Returns how many. */
int tt_scan(char *buf, int len)
{
	struct burn_drive_info *infos = NULL;
	unsigned int n = 0, i;
	int count = 0, ret;
	char adr[BURN_DRIVE_ADR_LEN];
	if (len > 0)
		buf[0] = 0;
	if (!tt_init())
		return -1;
	/* burn_drive_scan_and_grab (tt_grab) leaves libburn's whitelist
	 * holding only the drive it grabbed, and a scan skips every drive not
	 * on a non-empty whitelist: clear it, or after one burn the list
	 * would show only that drive. */
	burn_drive_clear_whitelist();
	/* The scan runs in a libburn thread that fills in infos and n: it
	 * must be asked again until it says it is done, or that thread writes
	 * into this function's stack after it has returned. */
	while ((ret = burn_drive_scan(&infos, &n)) == 0)
		usleep(2000);
	if (ret < 0)
		return -1;
	for (i = 0; i < n; i++) {
		char line[BURN_DRIVE_ADR_LEN + 64];
		if (!infos[i].write_cdr && !infos[i].write_cdrw)
			continue;
		if (burn_drive_get_adr(&infos[i], adr) <= 0)
			continue;
		snprintf(line, sizeof(line), "%s\t%s %s\n", adr, infos[i].vendor, infos[i].product);
		if (strlen(buf) + strlen(line) + 1 < (size_t) len) {
			strcat(buf, line);
			count++;
		}
	}
	burn_drive_info_free(infos);
	return count;
}

/* Grabs the drive at `adr` for writing. NULL on failure, with `err`. */
void *tt_grab(const char *adr, char *name, int namelen, char *err, int errlen)
{
	struct burn_drive_info *infos = NULL;
	char a[BURN_DRIVE_ADR_LEN];
	if (!tt_init()) {
		snprintf(err, errlen, "libburn couldn't start");
		return NULL;
	}
	snprintf(a, sizeof(a), "%s", adr);
	if (burn_drive_scan_and_grab(&infos, a, 1) != 1 || infos == NULL) {
		tt_messages(err, errlen);
		if (!err[0])
			snprintf(err, errlen, "%s: can't use this drive (no permission, or it is busy)", adr);
		return NULL;
	}
	snprintf(name, namelen, "%s %s", infos[0].vendor, infos[0].product);
	return infos;
}

void tt_release(void *h, int eject)
{
	struct burn_drive_info *infos = h;
	if (infos == NULL)
		return;
	burn_drive_release(infos[0].drive, eject);
	burn_drive_info_free(infos);
}

/* What is in the drive. kind: 0 none, 1 CD-R, 2 CD-RW, 3 other.
 * capacity: the latest LBA the lead-out may start at (sectors of audio
 * after the 2-second gap), or -1 when the disc doesn't say. Returns 0
 * when the drive still isn't ready after a minute. */
int tt_media(void *h, int *kind, int *blank, int *capacity)
{
	struct burn_drive *d = ((struct burn_drive_info *) h)[0].drive;
	enum burn_disc_status st;
	int pno = 0, start = 0, end = 0, waited = 0;
	char pname[80];
	*kind = 0;
	*blank = 0;
	*capacity = -1;
	while ((st = burn_disc_get_status(d)) == BURN_DISC_UNREADY) {
		if (++waited > 600)
			return 0;
		usleep(100000);
	}
	*blank = st == BURN_DISC_BLANK;
	if (st == BURN_DISC_EMPTY)
		return 1;
	if (burn_disc_get_profile(d, &pno, pname) > 0) {
		if (pno == 0x09)
			*kind = 1;
		else if (pno == 0x0a)
			*kind = 2;
		else if (pno != 0)
			*kind = 3;
	}
	if (*kind == 1 || *kind == 2) {
		burn_disc_read_atip(d);
		if (burn_drive_get_start_end_lba(d, &start, &end, 0) == 1 && end > 0)
			*capacity = end;
	}
	return 1;
}

typedef int (*tt_progress)(void *ctx, int done, int total);

/* Waits for the drive to go idle, reporting progress; `progress`
 * returning nonzero cancels. */
static void tt_wait(struct burn_drive *d, tt_progress progress, void *ctx, int blanking)
{
	struct burn_progress p;
	enum burn_drive_status s;
	while (burn_drive_get_status(d, NULL) == BURN_DRIVE_SPAWNING)
		usleep(100000);
	while ((s = burn_drive_get_status(d, &p)) != BURN_DRIVE_IDLE) {
		int done = blanking ? p.sector : p.sector + p.start_sector;
		int total = blanking ? 0x10000 : p.sectors;
		if (progress && progress(ctx, done, total))
			burn_drive_cancel(d);
		usleep(200000);
	}
}

/* Blanks a CD-RW. 1 on success. */
int tt_blank(void *h, int fast, tt_progress progress, void *ctx, char *err, int errlen)
{
	struct burn_drive *d = ((struct burn_drive_info *) h)[0].drive;
	if (!burn_disc_erasable(d)) {
		snprintf(err, errlen, "this disc can't be blanked");
		return 0;
	}
	burn_disc_erase(d, fast);
	tt_wait(d, progress, ctx, 1);
	tt_messages(err, errlen);
	return burn_drive_wrote_well(d) ? 1 : 0;
}

/* Sets one CD-Text item of block 0 (ISO-8859-1 text). */
static void tt_text(struct burn_session *s, struct burn_track *t, const char *item, const char *text)
{
	if (text == NULL || !text[0])
		return;
	if (t)
		burn_track_set_cdtext(t, 0, 0, (char *) item, (unsigned char *) text, strlen(text) + 1, 0);
	else
		burn_session_set_cdtext(s, 0, 0, (char *) item, (unsigned char *) text, strlen(text) + 1, 0);
}

/* Writes an audio CD disc-at-once. Track i's audio (its index 00 gap,
 * then the rest up to the next track's gap) is read from fds[i], sizes[i]
 * bytes. pregaps[i]: sectors of index 00; indices: further index points
 * (sectors after index 01), nidx[i] of them per track in order; flags[i]:
 * bit 0 pre-emphasis, bit 1 digital copy permitted. Text (ISO-8859-1,
 * NULL for none) goes on as CD-Text when cd_text. speed: kB/s, 0 for the
 * drive's best. 1 on success; on failure `err` says why. */
int tt_write(void *h, int ntracks, const int *fds, const long long *sizes, const int *pregaps,
	     const int *nidx, const int *indices, const int *flags, const char **titles, const char **performers,
	     const char *album, const char *band, int cd_text, int speed, int simulate,
	     tt_progress progress, void *ctx, char *err, int errlen)
{
	struct burn_drive *d = ((struct burn_drive_info *) h)[0].drive;
	struct burn_disc *disc;
	struct burn_session *session;
	struct burn_write_opts *opts;
	char reasons[BURN_REASONS_LEN];
	int i, k, at = 0, ok = 0;
	int codes[8] = {0}, copyrights[8] = {0}, languages[8] = {0x09};

	err[0] = 0;
	burn_msgs_obtain("NEVER", &k, reasons, &k, reasons); /* clear the queue */
	disc = burn_disc_create();
	session = burn_session_create();
	burn_disc_add_session(disc, session, BURN_POS_END);
	burn_session_free(session); /* the disc holds it */
	if (cd_text) {
		burn_session_set_cdtext_par(session, codes, copyrights, languages, 0);
		tt_text(session, NULL, "TITLE", album);
		tt_text(session, NULL, "PERFORMER", band);
	}
	for (i = 0; i < ntracks; i++) {
		struct burn_track *t = burn_track_create();
		struct burn_source *src;
		int mode = BURN_AUDIO;
		if (flags[i] & 1)
			mode |= BURN_PREEMPHASIS;
		if (flags[i] & 2)
			mode |= BURN_COPY;
		burn_track_define_data(t, 0, 0, 1, mode);
		/* libburn closes the descriptor it's given when it's done with
		 * the source: give it a copy, so the caller can close its own
		 * whatever happens here. */
		src = burn_fd_source_new(dup(fds[i]), -1, (off_t) sizes[i]);
		if (src == NULL || burn_track_set_source(t, src) != BURN_SOURCE_OK) {
			snprintf(err, errlen, "libburn couldn't take track %d's audio", i + 1);
			if (src)
				burn_source_free(src);
			burn_track_free(t);
			goto out;
		}
		burn_source_free(src);
		if (pregaps[i] > 0 || nidx[i] > 0) {
			int n = 1;
			if (pregaps[i] > 0) {
				burn_track_set_index(t, 0, 0, 0);
				burn_track_set_index(t, 1, pregaps[i], 0);
			} else {
				burn_track_set_index(t, 1, 0, 0);
			}
			for (k = 0; k < nidx[i]; k++)
				burn_track_set_index(t, ++n, pregaps[i] + indices[at + k], 0);
		}
		at += nidx[i];
		if (cd_text) {
			tt_text(session, t, "TITLE", titles[i]);
			tt_text(session, t, "PERFORMER", performers[i]);
		}
		burn_session_add_track(session, t, BURN_POS_END);
		burn_track_free(t);
	}
	opts = burn_write_opts_new(d);
	burn_write_opts_set_write_type(opts, BURN_WRITE_SAO, BURN_BLOCK_SAO);
	burn_write_opts_set_simulate(opts, simulate ? 1 : 0);
	burn_write_opts_set_underrun_proof(opts, 1);
	burn_write_opts_set_perform_opc(opts, 1);
	burn_drive_set_speed(d, 0, speed);
	if (burn_precheck_write(opts, disc, reasons, 0) <= 0) {
		snprintf(err, errlen, "%s", reasons);
		burn_write_opts_free(opts);
		goto out;
	}
	burn_disc_write(opts, disc);
	burn_write_opts_free(opts);
	tt_wait(d, progress, ctx, 0);
	ok = burn_drive_wrote_well(d) ? 1 : 0;
	if (!ok) {
		tt_messages(err, errlen);
		if (!err[0])
			snprintf(err, errlen, "the drive reported a failed burn");
	}
out:
	burn_disc_free(disc);
	return ok;
}
