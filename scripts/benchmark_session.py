#!/usr/bin/env python3
"""Compare status-call overhead with and without a persistent MCP connection."""
import argparse
import json
from pathlib import Path
import statistics
import subprocess
import time


CLI = Path(__file__).resolve().parents[1] / "backend/target/release/iphone-harness"


def invoke(*args, requests=None):
    result = subprocess.run([CLI, *args], input=requests, capture_output=True,
                            text=True, check=True, timeout=30)
    return result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--requests", type=int, default=12)
    parser.add_argument("--rounds", type=int, default=3)
    options = parser.parse_args()
    if options.requests < 1 or options.rounds < 1:
        parser.error("--requests and --rounds must be positive")
    if not json.loads(invoke("status", "--json"))["ready"]:
        parser.exit(1, "Select a reachable device before running the benchmark.\n")

    requests = "".join(json.dumps({"id": i, "tool": "iphone_status"}) + "\n"
                       for i in range(options.requests))
    separate, sessions = [], []
    for _ in range(options.rounds):
        start = time.perf_counter()
        for _ in range(options.requests):
            invoke("call", "iphone_status", "--json")
        separate.append(time.perf_counter() - start)

        start = time.perf_counter()
        responses = invoke("session", requests=requests)
        sessions.append(time.perf_counter() - start)
        ids = [json.loads(line)["id"] for line in responses.splitlines()]
        if ids != list(range(options.requests)):
            parser.exit(1, "The session did not complete every request.\n")

    print(json.dumps({
        "requests_per_round": options.requests,
        "rounds": options.rounds,
        "separate_median_ms": round(statistics.median(separate) * 1000),
        "session_median_ms": round(statistics.median(sessions) * 1000),
    }, indent=2))


if __name__ == "__main__":
    main()
