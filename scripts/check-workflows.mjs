// Offline schema check for the GitHub Actions features used in this repository.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";

const { parse } = createRequire(new URL("../ui/package.json", import.meta.url))("yaml");
function mapping(object, fields) {
  assert.ok(object && typeof object === "object" && !Array.isArray(object));
  for (const key of Object.keys(object)) assert.ok(fields.includes(key), "Unexpected field " + key);
}
for (const name of readdirSync(".github/workflows")) {
  const source = readFileSync(".github/workflows/" + name, "utf8");
  const workflow = parse(source, { uniqueKeys: true });
  mapping(workflow, ["name", "on", "permissions", "jobs", "concurrency", "env"]);
  assert.deepEqual(workflow.permissions, {});
  assert.equal(typeof workflow.concurrency.group, "string");
  assert.equal(typeof workflow.concurrency["cancel-in-progress"], "boolean");
  mapping(workflow.on, ["push", "pull_request", "schedule", "workflow_dispatch"]);
  assert.ok(workflow.jobs.guard);
  const release = name === "release.yml";
  if (release) assert.deepEqual(workflow.on, {push: {tags: ["v*"]}});
  else {
    assert.ok("pull_request" in workflow.on && "push" in workflow.on);
    assert.match(workflow.jobs.deep.if, /^github.event_name == 'schedule' \|\| github.event_name == 'workflow_dispatch'$/);
  }
  for (const [id, job] of Object.entries(workflow.jobs)) {
    const writer = release && id === "draft";
    mapping(job, ["if", "needs", "runs-on", "permissions", "steps", "timeout-minutes", "outputs", "env", "environment"]);
    assert.equal(job["runs-on"], "ubuntu-24.04");
    assert.deepEqual(job.permissions, {contents: writer ? "write" : "read"});
    if (id !== "guard") assert.ok(workflow.jobs[job.needs]);
    if (writer) {
      assert.equal(job.environment, "release-draft");
      assert.equal(job.needs, "build");
    } else {
      assert.ok(!JSON.stringify(job).includes("github.token"));
    }
    assert.ok(Array.isArray(job.steps) && job.steps.length);
    for (const step of job.steps) {
      mapping(step, ["id", "name", "uses", "with", "run", "shell", "env"]);
      assert.notEqual(typeof step.uses === "string", typeof step.run === "string");
      if (step.uses) {
        assert.ok(!writer);
        assert.match(step.uses, /^actions\/[a-z-]+@[0-9a-f]{40}$/);
        assert.ok(source.includes(step.uses + " # v"));
        if (step.uses.startsWith("actions/checkout@")) assert.equal(step.with["persist-credentials"], false);
      } else {
        assert.ok(!step.run.includes("${{"), "Pass context values through environment fields");
        assert.equal(spawnSync("bash", ["-n"], {input: step.run}).status, 0, step.name);
      }
    }
  }
}
console.log("Workflow YAML, field schemas, action pins, permissions and Bash syntax passed.");
