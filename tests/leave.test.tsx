// What an agent may do without asking, changed from the conversation. The
// agents are a real Claude Code and a real Codex with stand-in models.
import { expect, test } from "nsh/test";
import { open } from "./open";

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
  await app.wait(900);
  return app;
};
type App = Awaited<ReturnType<typeof enter>>;
const change = async (app: App, from: string, to: string) => {
  await app.press(`label:换权限，现在是${from}`);
  await app.waitFor(`label:权限 ${from}，已选`, { timeout: 3000 });
  await app.press(`label:权限 ${to}`);
};
const is = (app: App, now: string) => app.waitFor(`label:换权限，现在是${now}`, { timeout: 9000 });

test("Claude Code, by what its screen says", async () => {
  const app = await enter("换模型的");
  await app.press("Opus 5.6");
  await is(app, "自动判断");
  await change(app, "自动判断", "每次询问");
  await is(app, "每次询问");
  await change(app, "每次询问", "只做计划");
  await is(app, "只做计划");
  // It was not started for that: it is said, and all is as it was.
  await change(app, "只做计划", "全部允许");
  await app.waitFor("要用“全部允许”，得在电脑上带 --dangerously-skip-permissions 重开 Claude Code", { timeout: 12000 });
  await is(app, "只做计划");
  await app.press("label:换权限，现在是只做计划");
  await app.waitFor("这个会话里没有这一档", { timeout: 3000 });
  await app.press("label:取消");
  await change(app, "只做计划", "自动改文件");
  await is(app, "自动改文件");
  // Its record knows nothing of that yet; one who comes back sees it.
  await app.press("label:收起设置");
  await app.press("label:返回");
  await app.wait(900);
  await app.press("换模型的");
  await app.waitFor("改文件", { timeout: 9000 });
  // Words are words again.
  await app.type("label:发消息", "再说一次");
  await app.press("label:发送");
  await app.waitFor("再说一次", { timeout: 8000 });
  await app.wait(1500);
  expect(app.texts()).toContain("改文件");
}, 60000);

test("Codex, by its list", async () => {
  const app = await enter("换型号的");
  await app.press("GPT-5.4");
  await is(app, "自动改文件");
  // Everything is asked once more.
  await change(app, "自动改文件", "全部允许");
  await app.waitFor("label:确认全部允许", { timeout: 3000 });
  await app.wait(500);
  // Not that, but maybe another.
  await app.press("label:取消");
  await app.waitFor("label:权限 自动改文件，已选", { timeout: 3000 });
  await app.press("label:权限 全部允许");
  // A second tap at once is no answer.
  await app.press("label:确认全部允许");
  expect(app.count("label:确认全部允许")).toBe(1);
  await app.wait(500);
  await app.press("label:确认全部允许");
  await is(app, "全部允许");
  await change(app, "全部允许", "只做计划");
  await is(app, "只做计划");
  await change(app, "只做计划", "自动判断");
  await is(app, "自动判断");
  await app.press("label:收起设置");
  await app.type("label:发消息", "再说一次");
  await app.press("label:发送");
  await app.waitFor("再说一次", { timeout: 8000 });
  await app.wait(2000);
  // Now its record says so itself.
  expect(app.texts()).toContain("自动");
}, 60000);

test("Claude Code at work: nothing that could say yes for the person", async () => {
  const app = await enter("换模型的");
  await app.press("Opus 5.6");
  await is(app, "自动判断");
  await change(app, "自动判断", "每次询问");
  await is(app, "每次询问");
  await app.type("label:发消息", "跑很久");
  await app.press("label:发送");
  await app.waitFor("label:停止", { timeout: 8000 });
  await app.wait(2500);
  if (app.count("label:收起设置") === 0) await app.press("Opus 5.6");
  await change(app, "每次询问", "只做计划");
  await app.waitFor("等它停下来再换成这一档", { timeout: 3000 });
  await app.press("label:权限 自动改文件");
  await is(app, "自动改文件");
  expect(app.count("label:停止")).toBe(1);
}, 60000);
