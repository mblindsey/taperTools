#!/usr/bin/env bash
# Re-runs a CI or Release workflow run whose jobs failed only because GitHub
# had no runner for them. Called by .github/workflows/retry-no-runner.yml when
# a run of either workflow ends; see that file and TESTING.md.
#
# GitHub cancels a job that waits about 15 minutes in the queue without a
# runner (it has happened often to the macOS arm64 runners), with the
# annotation "The job was not acquired by Runner of type hosted even after
# multiple attempts". This script re-runs the run's failed jobs (the ones
# that never started, plus the jobs that were skipped because they needed
# them) only when every job that failed or was cancelled carries that
# annotation. A real failure, such as a failing test, is never re-run.
#
# It also leaves a run alone when:
# - the run has already had MAX_ATTEMPTS attempts;
# - it is a pull request's run and the pull request is closed or has newer
#   commits (the newer run replaces it, and re-running the old one would
#   cancel the new one, since they share a concurrency group);
# - it is CI for a push to main and main has moved on (the newer merge's run
#   builds the same things).
# Release runs (release.yml, which builds and publishes a new tag) are
# always retried up to the cap: nothing else will publish that version.
#
# Environment:
#   GH_REPO       owner/name (set by Actions as GITHUB_REPOSITORY)
#   RUN_ID        the workflow run to look at
#   MAX_ATTEMPTS  stop after this many attempts in all (default 6)
#   DRY_RUN=1     say what would happen, but re-run nothing
# Needs `gh` and `jq`, and a token (GH_TOKEN) that can read checks, pull
# requests and contents and write actions.
#
# To try it on a past run from your own computer (it only reads):
#   GH_REPO=mblindsey/tapertools RUN_ID=<id> DRY_RUN=1 ci/retry-no-runner.sh

set -euo pipefail

: "${GH_REPO:?set GH_REPO to owner/name}"
: "${RUN_ID:?set RUN_ID to a workflow run id}"
MAX_ATTEMPTS=${MAX_ATTEMPTS:-6}
DRY_RUN=${DRY_RUN:-0}
NO_RUNNER='not acquired by Runner'

summary() {
  echo "$1"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$1" >> "$GITHUB_STEP_SUMMARY"; fi
}
done_() { summary "$1"; exit 0; }

run=$(gh api "repos/$GH_REPO/actions/runs/$RUN_ID")
status=$(jq -r .status <<< "$run")
conclusion=$(jq -r .conclusion <<< "$run")
attempt=$(jq -r .run_attempt <<< "$run")
event=$(jq -r .event <<< "$run")
path=$(jq -r .path <<< "$run")
branch=$(jq -r .head_branch <<< "$run")
sha=$(jq -r .head_sha <<< "$run")
url=$(jq -r .html_url <<< "$run")
summary "Run [$(jq -r .name <<< "$run") #$(jq -r .run_number <<< "$run"), attempt $attempt]($url): $event on $branch, $status, $conclusion."

[ "$status" = completed ] || done_ "Still running; nothing to do."
case "$conclusion" in
  failure|cancelled|timed_out|startup_failure) ;;
  *) done_ "It didn't fail; nothing to do." ;;
esac

# Leave runs that a newer run has replaced.
if [ "$event" = pull_request ]; then
  pr=$(jq -r '.pull_requests[0].number // empty' <<< "$run")
  if [ -z "$pr" ]; then
    # A pull request from a fork isn't listed on the run; find it by commit.
    pr=$(gh api "repos/$GH_REPO/commits/$sha/pulls" --jq '[.[] | select(.state == "open")][0].number // empty')
  fi
  [ -n "$pr" ] || done_ "Couldn't find an open pull request for $sha; not retrying."
  read -r state head < <(gh api "repos/$GH_REPO/pulls/$pr" --jq '[.state, .head.sha] | @tsv')
  [ "$state" = open ] || done_ "Pull request #$pr is $state; not retrying."
  [ "$head" = "$sha" ] || done_ "Pull request #$pr has newer commits; their run replaces this one."
elif [ "$event" = push ] && [ "$path" = .github/workflows/ci.yml ] && [ "$branch" = main ]; then
  main=$(gh api "repos/$GH_REPO/commits/main" --jq .sha)
  [ "$main" = "$sha" ] || done_ "main has moved on to ${main::7}; that merge's run replaces this one."
fi

# The jobs of this attempt that failed or were cancelled (skipped jobs are
# the ones that needed them; re-running the failed jobs runs those too).
jobs="[]"
page=1
while :; do
  batch=$(gh api "repos/$GH_REPO/actions/runs/$RUN_ID/attempts/$attempt/jobs?per_page=100&page=$page" --jq .jobs)
  jobs=$(jq -s 'add' <(echo "$jobs") <(echo "$batch"))
  [ "$(jq length <<< "$batch")" -eq 100 ] || break
  page=$((page + 1))
done
bad=$(jq -c '[.[] | select(.conclusion == "failure" or .conclusion == "cancelled" or .conclusion == "timed_out" or .conclusion == "startup_failure") | {id, name, conclusion}]' <<< "$jobs")
[ "$(jq length <<< "$bad")" -gt 0 ] || done_ "No job failed (the run was cancelled before its jobs started, such as by a newer push); nothing to do."

no_runner=()
other=()
while IFS=$'\t' read -r id name concl; do
  # A job's id is also its check run's id; its annotations say why it ended.
  # (Read them whole before searching: grep -q stopping early would make
  # the pipeline fail under pipefail.)
  notes=$(gh api "repos/$GH_REPO/check-runs/$id/annotations?per_page=100" --jq '.[].message')
  if grep -qF "$NO_RUNNER" <<< "$notes"; then
    no_runner+=("$name")
  else
    other+=("$name ($concl)")
  fi
done < <(jq -r '.[] | [.id, .name, .conclusion] | @tsv' <<< "$bad")

if [ "${#other[@]}" -gt 0 ]; then
  done_ "Not retrying: these jobs failed or were cancelled for a reason other than a missing runner: $(IFS=';'; echo "${other[*]}")."
fi
summary "Every failed job got no runner: $(IFS=';'; echo "${no_runner[*]}")."

if [ "$attempt" -ge "$MAX_ATTEMPTS" ]; then
  echo "::warning::$url still had no runner after $attempt attempts; not retrying again."
  done_ "Giving up after $attempt attempts (the cap is $MAX_ATTEMPTS). Re-run the failed jobs by hand later."
fi

if [ "$DRY_RUN" = 1 ]; then
  done_ "Dry run: would re-run the failed jobs (attempt $((attempt + 1)) of at most $MAX_ATTEMPTS)."
fi
if ! gh api -X POST "repos/$GH_REPO/actions/runs/$RUN_ID/rerun-failed-jobs" > /dev/null; then
  # Usually because it was re-run a moment ago (by hand, or by the other
  # trigger of retry-no-runner.yml) and is running again.
  echo "::warning::Couldn't re-run $url; it may already be running again."
  exit 0
fi
summary "Re-running the failed jobs (attempt $((attempt + 1)) of at most $MAX_ATTEMPTS)."
