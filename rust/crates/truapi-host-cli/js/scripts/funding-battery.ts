/// <reference path="../runner.ts" />
// The funding battery's product script. Run it with `make e2e-funding-cli`.
//
// `scripts/battery.sh` runs it twice around a host restart:
// `TRUAPI_FUNDING_STAGE=start` runs the cases in `funding-e2e.ts` and keeps
// their rows in `TRUAPI_FUNDING_STATE`; `TRUAPI_FUNDING_STAGE=resume`
// finishes the session left open and writes the report with every row.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";
import type { DiagnosisRow } from "../diagnosis.ts";
import {
  cliModalityDiagnosisReportMetadata,
  renderDiagnosisReport,
} from "../diagnosis-report.ts";
import {
  type FundingRun,
  type ResumedSession,
  runFundingResume,
  runFundingStart,
  stringify,
} from "../funding-e2e.ts";

const report = cliModalityDiagnosisReportMetadata(
  process.env.TRUAPI_CLI_HOST_ROLE,
  "Funding",
);
const REPORT_PATH =
  process.env.TRUAPI_BATTERY_REPORT_PATH ||
  fileURLToPath(
    new URL(
      `../../../../../explorer/diagnosis-reports/funding/${report.filename}`,
      import.meta.url,
    ),
  );

const {
  TRUAPI_FUNDING_LOG: hostLog,
  TRUAPI_FUNDING_WORKER_LOG: workerLog,
  TRUAPI_FUNDING_STATE: statePath,
  TRUAPI_FUNDING_STAGE: stage,
} = process.env;
// The provider whose worker the battery runs.
const provider = process.env.TRUAPI_FUNDING_WORKERS?.split("=")[0]?.trim();
if (!hostLog || !workerLog || !statePath || !provider) {
  throw new Error(
    "run the funding battery through scripts/battery.sh --funding-host",
  );
}
const run: FundingRun = { hostLog, workerLog, provider };

const login = await truapi.account.requestLogin({ reason: undefined });
if (
  !login.isOk() ||
  !["Success", "AlreadyConnected"].includes(String(login.value))
) {
  throw new Error(`login failed: ${stringify(login)}`);
}

interface Saved {
  rows: DiagnosisRow[];
  resumed?: ResumedSession;
}

const print = (rows: DiagnosisRow[]) => {
  for (const row of rows) {
    const mark = row.status === "pass" ? "✅" : "❌";
    console.log(`${mark} ${row.id} (${row.durationMs}ms) ${row.output}`);
  }
};

if (stage === "start") {
  const { rows, resumed } = await runFundingStart(truapi, run);
  print(rows);
  writeFileSync(statePath, JSON.stringify({ rows, resumed } satisfies Saved));
} else {
  const saved: Saved = JSON.parse(readFileSync(statePath, "utf8"));
  const resumedRows = await runFundingResume(truapi, run, saved.resumed);
  print(resumedRows);
  const rows = [...saved.rows, ...resumedRows];
  mkdirSync(dirname(REPORT_PATH), { recursive: true });
  writeFileSync(REPORT_PATH, renderDiagnosisReport(report.title, rows));
  console.log(`funding battery: report saved to ${REPORT_PATH}`);
  const failures = rows.filter((row) => row.status !== "pass");
  if (failures.length > 0) {
    throw new Error(
      `funding battery failed ${failures.length} of ${rows.length} cases:\n${failures
        .map((row) => `${row.id}: ${row.output}`)
        .join("\n")}`,
    );
  }
  console.log(`funding battery: ${rows.length} cases passed`);
}
