"""Run: python3 examples/telemetry.py | anytop --input -"""
import json
import time

for step in range(101):
    print(json.dumps({"type": "progress", "id": "Training", "current": step, "total": 100}), flush=True)
    print(json.dumps({"type": "metric", "id": "Loss", "value": 1 / (step + 1), "unit": ""}), flush=True)
    if step % 10 == 0:
        print(json.dumps({"type": "log", "id": "Events", "message": f"Finished step {step}"}), flush=True)
    time.sleep(0.1)
