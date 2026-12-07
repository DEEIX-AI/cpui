// Issue triage: gives a new issue its type and platform labels from what it says, also one filed
// through the API, which no issue form touches.
//
// - Type: from the form it follows, else from a `fix:`, `feat:` or `docs:` title. A type already
//   set is kept.
// - Platform labels: only where the issue concerns those platforms alone, as the form's field says
//   or the start of the title does. Where a problem was seen is not enough, and "Windows" at the
//   start of a sentence may mean windows, so a title counts only in the forms below.
// - Documentation and question forms get their label too.
//
// Anything unclear is left for a maintainer. Labels are only added, and no comment is posted.

const FORMS = [
  { heading: "What happened", type: "Bug" },
  { heading: "What you are building", type: "Feature" },
  { heading: "Page or item", type: "Task", label: "documentation" },
  { heading: "Your question", type: "Task", label: "question" },
];

const TITLES = [
  [/^(fix|bug)(\(.+?\))?!?:/i, "Bug"],
  [/^feat(\(.+?\))?!?:/i, "Feature"],
  [/^(docs|perf|refactor|chore)(\(.+?\))?!?:/i, "Task"],
];

// Each platform's name in the form's field, and how a title starts when it is about it.
const PLATFORMS = [
  ["windows", /Windows/, /^(\[windows\]|windows\s*([:：]|上|下|1[01]\b)|(on|in) windows\b)/i],
  ["macos", /macOS/, /^(\[macos\]|((on|in) )?macos\b)/i],
  ["linux", /Linux/, /^(\[linux\]|((on|in) )?(linux|wayland|x11)\b)/i],
  ["android", /Android/, /^(\[android\]|((on|in) )?android\b)/i],
  ["ios", /\biOS\b/, /^(\[ios\]|((on|in) )?ios\b)/i],
  ["web", /Browser/, /^(\[web\]|\[wasm\]|wasm\b|in (the |a )?browser\b)/i],
];

// The answer under a form's heading; "" without the heading.
const answer = (body, heading) => {
  const part = body.split(/^### /m).find((section) => section.startsWith(heading));
  return part ? part.slice(part.indexOf("\n") + 1).trim() : "";
};

module.exports = async ({ github, context, core }) => {
  const { owner, repo } = context.repo;
  const issue = context.payload.issue;
  const body = issue.body ?? "";
  const form = FORMS.find(({ heading }) => new RegExp(`^### ${heading}`, "m").test(body));
  const type = form?.type ?? TITLES.find(([title]) => title.test(issue.title))?.[1];

  if (type && !issue.type) {
    const { data } = await github.rest.issues.update({ owner, repo, issue_number: issue.number, type });
    // A token that may not set types has the change dropped without an error.
    if (data.type?.name !== type) core.warning(`The type ${type} was not set.`);
  }

  const field = answer(body, "Only on these platforms") || answer(body, "Only for these platforms");
  // Tags before the platform, such as "[提案]", do not count.
  const title = issue.title.replace(/^\s*\[(?!windows|macos|linux|android|ios|web|wasm)[^\]]*\]\s*/i, "");
  const platforms = PLATFORMS.filter(([, named, starts]) => named.test(field) || starts.test(title));
  const labels = [form?.label, ...platforms.map(([name]) => `platform: ${name}`)]
    .filter((label) => label && !issue.labels.some((had) => had.name === label));
  if (labels.length) {
    await github.rest.issues.addLabels({ owner, repo, issue_number: issue.number, labels });
  }
};
