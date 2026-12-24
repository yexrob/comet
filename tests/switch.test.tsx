// The model and how long it thinks, changed from the conversation. The agents
// are a real Claude Code, its things in a folder of its own, and a real
// Codex; what they say comes from stand-in models.
import { expect, test } from "nsh/test";
import { open } from "./open";

const enter = async (name: string) => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor(name, { timeout: 20000 });
  await app.wait(500);
  await app.press(name);
  await app.waitFor("OK", { timeout: 20000 });
  return app;
};

test("Claude Code, in a conversation that has begun", async () => {
  const app = await enter("换模型的");
  await app.waitFor("Opus 5.6", { timeout: 8000 });
  await app.press("Opus 5.6");
  await app.press("label:换模型");
  await app.waitFor("label:模型 Opus，已选", { timeout: 3000 });
  // It asks once more on its screen, which is answered for the person.
  await app.press("label:模型 Sonnet");
  await app.waitFor("Sonnet 5.6", { timeout: 12000 });
  await app.press("label:收起设置");
  await app.type("label:发消息", "再说一次");
  await app.press("label:发送");
  await app.wait(1500);
  expect(app.texts()).toContain("Sonnet 5.6");
  await app.press("Sonnet 5.6");
  await app.drag("label:思考等级 中", { x: 80 });
  await app.waitFor("label:思考等级 高", { timeout: 3000 });
  await app.wait(3000);
  // It is in its own record now, or the knob would have gone back.
  expect(app.count("label:思考等级 高")).toBe(1);
}, 60000);

test("Codex, by the lists it has on its screen", async () => {
  const app = await enter("换型号的");
  await app.waitFor("GPT-5.4", { timeout: 8000 });
  await app.press("GPT-5.4");
  await app.press("label:换模型");
  await app.waitFor("label:模型 GPT-6.2 Sol", { timeout: 8000 });
  await app.press("label:模型 GPT-6.2 Sol");
  await app.waitFor("label:思考等级 高", { timeout: 8000 });
  await app.press("label:思考等级 高");
  await app.waitFor("GPT-6.2 Sol", { timeout: 8000 });
  await app.waitFor("label:思考等级 高", { timeout: 8000 });
  await app.wait(500);
  // The knob goes through both of its lists.
  await app.drag("label:思考等级 高", { x: -160 });
  await app.waitFor("label:思考等级 低", { timeout: 3000 });
  await app.wait(4000);
  expect(app.count("label:思考等级 低")).toBe(1);
  // A list that is folded up is closed there, too: words are words again.
  await app.press("label:换模型");
  await app.waitFor("label:模型 GPT-6.2 Sol，已选", { timeout: 8000 });
  await app.press("label:取消");
  await app.wait(1500);
  await app.type("label:发消息", "再说一次");
  await app.press("label:发送");
  await app.waitFor("再说一次", { timeout: 8000 });
}, 60000);
