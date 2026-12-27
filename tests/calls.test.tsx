// What a message can name (`/`, `@`, `$`), and words an agent at work reads
// at once. The agents are a real Claude Code and a real Codex; what they say
// comes from stand-in models. "跑很久" has them run a command of 25 seconds.
import { expect, test } from "nsh/test";
import { open } from "./open";

const field = "label:发消息";

const enter = async (name: string) => {
  const app = await open("..", { network: "live", colorScheme: "dark" });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor(name, { timeout: 20000 });
  await app.wait(500);
  await app.press(name);
  await app.waitFor("OK", { timeout: 20000 });
  await app.wait(400);
  return app;
};
const compact = "label:/compact，压缩对话，腾出上下文";

test("Claude Code: its commands, one's own, and files", async () => {
  const app = await enter("换模型的");
  await app.type(field, "/");
  await app.waitFor(compact, { timeout: 3000 });
  // It is over the line, inside the same glass.
  expect(app.layout(compact)!.y).toBeLessThan(app.layout(field)!.y);
  await app.type(field, "h");
  await app.waitFor("label:/hi，Say hi to somebody", { timeout: 12000 });
  await app.press("label:/hi，Say hi to somebody");
  await app.wait(200);
  // Chosen is not sent.
  expect(app.value(field)).toBe("/hi ");
  expect(app.texts()).toContain("后面可以写：<name>");
  await app.type(field, "Bob");
  expect(app.count(compact)).toBe(0);
  await app.press("label:发送");
  await app.waitFor("/hi Bob", { timeout: 8000 });
  // A file, by some of its letters, in the middle of words.
  await app.wait(800);
  await app.type(field, "看一下@mynt");
  await app.waitFor("label:提到 src/deep/my notes.txt", { timeout: 8000 });
  await app.press("label:提到 src/deep/my notes.txt");
  await app.wait(200);
  expect(app.value(field)).toBe('看一下 @"src/deep/my notes.txt" ');
  await app.press("label:发送");
  await app.waitFor('看一下 @"src/deep/my notes.txt"', { timeout: 8000 });
  // A folder is gone into.
  await app.type(field, "@");
  await app.press("label:提到 src/");
  await app.wait(200);
  expect(app.value(field)).toBe("@src/");
  await app.waitFor("label:提到 src/main.rs", { timeout: 3000 });
  expect(app.count("label:提到 src/")).toBe(0);
  await app.clear(field);
  // Comet has the models itself.
  await app.type(field, "/model");
  await app.press("label:/model，换模型");
  await app.waitFor("label:模型 Opus，已选", { timeout: 3000 });
  expect(app.value(field)).toBe("");
  await app.press("label:收起设置");
  // What it opens in its terminal is seen there.
  await app.type(field, "/status");
  await app.press("label:发送");
  await app.wait(1200);
  expect(app.count(field)).toBe(0);
}, 60000);

test("Claude Code reads at once what is said while a command runs", async () => {
  const app = await enter("换模型的");
  await app.type(field, "跑很久");
  await app.press("label:发送");
  await app.waitUntil(() => app.texts().some((t) => t.startsWith("运行：等很久")), { timeout: 10000 });
  await app.wait(2500);
  const said = Date.now();
  await app.type(field, "先说说进度");
  await app.press("label:发送");
  await app.waitFor("先说说进度", { timeout: 5000 });
  // The command has 20 seconds left, and goes on.
  await app.waitUntil(() => app.count("label:立即送达") === 0 && app.texts().filter((t) => t === "OK").length > 1, { timeout: 8000 });
  expect(Date.now() - said).toBeLessThan(9000);
  await app.waitUntil(() => app.texts().some((t) => t.startsWith("后台在跑")), { timeout: 5000 });
  expect(app.texts()).not.toContain("已中断");
}, 60000);

test("Claude Code reads what is said once it has compacted", async () => {
  const app = await enter("换模型的");
  await app.type(field, "/compact ");
  await app.press("label:发送");
  await app.wait(2500);
  await app.type(field, "压缩时说的");
  await app.press("label:发送");
  // The keys to send it at once do nothing now.
  await app.waitFor("正在压缩对话，压缩完就读", { timeout: 6000 });
  expect(app.count("label:立即送达")).toBe(0);
  await app.waitUntil(() => app.count("正在压缩对话，压缩完就读") === 0 && app.texts().filter((t) => t === "压缩时说的").length === 1, { timeout: 20000 });
  expect(app.count("label:立即送达")).toBe(0);
}, 60000);

test("a message is quoted, and the answer shows what it is to", async () => {
  const app = await enter("换模型的");
  await app.press("label:引用回复 >> nth=0");
  await app.waitUntil(() => app.value(field) === "> OK\n\n", { timeout: 3000 });
  await app.type(field, "就这么办");
  await app.press("label:发送");
  // The quote stands over the answer, without its mark.
  await app.waitFor("就这么办", { timeout: 8000 });
  expect(app.texts().some((t) => t.startsWith("> "))).toBe(false);
}, 60000);

test("Codex: skills, and words that wait are shown", async () => {
  const app = await enter("换型号的");
  await app.type(field, "$ti");
  await app.waitFor("label:$tidy，Tidies the tests", { timeout: 12000 });
  await app.press("label:$tidy，Tidies the tests");
  await app.wait(200);
  expect(app.value(field)).toBe("$tidy ");
  await app.press("label:发送");
  // Its own list on the screen does not take the Return.
  await app.waitUntil(() => app.texts().includes("$tidy") && app.texts().filter((t) => t === "OK").length > 1, { timeout: 8000 });
  await app.type(field, "跑很久");
  await app.press("label:发送");
  await app.waitFor("label:停止", { timeout: 8000 });
  await app.wait(2500);
  // Some would do nothing now.
  await app.type(field, "/compact ");
  await app.press("label:发送");
  await app.waitFor("Codex 停下来后才能用这个命令", { timeout: 3000 });
  await app.clear(field);
  await app.type(field, "换个做法");
  await app.press("label:发送");
  await app.waitFor("这一步做完就读", { timeout: 3000 });
  expect(app.texts()).toContain("换个做法");
  await app.press("label:打断并送达");
  await app.waitUntil(() => app.count("label:打断并送达") === 0 && app.texts().filter((t) => t === "换个做法").length === 1, { timeout: 8000 });
}, 60000);

// On a Mac (COMET_MAC_CLIENT).
test("with the keys", async () => {
  const app = await enter("换模型的");
  await app.type(field, "/");
  await app.waitFor(compact, { timeout: 3000 });
  await app.keyboard.press("down");
  await app.keyboard.press("enter");
  await app.wait(200);
  expect(app.value(field)).toBe("/context ");
  await app.clear(field);
  await app.type(field, "/compa");
  await app.keyboard.press("tab");
  await app.wait(200);
  expect(app.value(field)).toBe("/compact ");
  await app.clear(field);
  await app.type(field, "@main");
  await app.waitFor("label:提到 src/main.rs", { timeout: 8000 });
  // Put away, Return sends what is there.
  await app.keyboard.press("escape");
  await app.wait(200);
  expect(app.count("label:提到 src/main.rs")).toBe(0);
  expect(app.value(field)).toBe("@main");
  await app.keyboard.press("enter");
  await app.waitFor("@main", { timeout: 8000 });
  expect(app.value(field)).toBe("");
}, 60000);
