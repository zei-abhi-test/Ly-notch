import json
import time

PIPE_PATH = r"\\.\pipe\notch-ipc"


def send_activity(payload: dict) -> None:
    with open(PIPE_PATH, "w", encoding="utf-8") as pipe:
        pipe.write(json.dumps(payload) + "\n")
        pipe.flush()


def main() -> None:
    activity_id = "ly-notch-demo-build"
    total_steps = 10

    for step in range(1, total_steps + 1):
        send_activity(
            {
                "id": activity_id,
                "app": "Antigravity",
                "title": "Compiling ly-notch",
                "subtitle": f"Step {step}/{total_steps}",
                "status": "running",
                "progress": step / total_steps,
                "accent": "#38BDF8",
                "ttl_ms": 5000,
            }
        )
        time.sleep(0.25)

    send_activity(
        {
            "id": activity_id,
            "app": "Antigravity",
            "title": "Build complete",
            "subtitle": "All crates linked",
            "status": "success",
            "progress": 1.0,
            "accent": "#22C55E",
            "ttl_ms": 1500,
        }
    )
    time.sleep(1.5)

    send_activity({"id": activity_id, "status": "dismiss"})


if __name__ == "__main__":
    main()
