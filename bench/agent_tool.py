# Agent tool benchmark: read a JSON job file, run the shell command it holds,
# change the fields (attempts, status, last_exit, last_output) and write the
# JSON file back. Same work as agent_tool.mach. Plain standard library only.
import json
import subprocess
import sys

path = sys.argv[1]
with open(path, "r", encoding="utf-8") as f:
    job = json.load(f)

result = subprocess.run(job["command"], shell=True, stdout=subprocess.PIPE)
output = result.stdout.decode("utf-8", errors="replace")

job["attempts"] = job["attempts"] + 1
job["status"] = "ok" if result.returncode == 0 else "failed"
job["last_exit"] = result.returncode
job["last_output"] = output

with open(path, "w", encoding="utf-8") as f:
    json.dump(job, f, ensure_ascii=False, separators=(",", ":"))
    f.write("\n")

print(job["attempts"], job["status"], job["last_exit"], len(output))
