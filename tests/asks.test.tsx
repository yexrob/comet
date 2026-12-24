// An agent asks which of several, and is answered from its conversation. The
// agent is a real Claude Code; what it asks comes from a stand-in model.
import { expect, test } from "nsh/test";
import { open } from "./open";

const enter = async (name: string, colorScheme: "light" | "dark") => {
  const app = await open("..", { network: "live", colorScheme });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor(name, { timeout: 20000 });
  await app.wait(500);
  await app.press(name);
  await app.waitFor("结账页的按钮用哪种样式？", { timeout: 15000 });
  await app.wait(900);
  return app;
};

test("two questions, one with several answers, dark", async () => {
  const app = await enter("问两个", "dark");
  await app.screenshot(".nsh/shots/asks-dark.png");
  await app.press("label:跟随系统");
  await app.press("label:购物车");
  await app.press("label:会员中心");
  await app.press("label:订单详情");
  await app.press("label:订单详情");
  await app.wait(400);
  await app.screenshot(".nsh/shots/asks-chosen-dark.png");
  await app.press("提交");
  await app.waitFor("OK", { timeout: 12000 });
  await app.wait(600);
  await app.screenshot(".nsh/shots/asks-done-dark.png");
  expect(app.texts()).toContain("跟随系统");
  expect(app.texts()).toContain("购物车, 会员中心");
});

test("one question takes one press, light", async () => {
  const app = await enter("问一个", "light");
  await app.screenshot(".nsh/shots/asks-one-light.png");
  await app.press("label:描边按钮");
  await app.waitFor("OK", { timeout: 12000 });
  expect(app.texts()).toContain("描边按钮");
  expect(app.texts()).not.toContain("和首页一致");
});

test("own words, light", async () => {
  const app = await enter("自己写", "light");
  await app.type("label:发消息", "3 种都不要");
  await app.press("label:发送");
  await app.wait(500);
  await app.press("label:购物车");
  await app.type("label:发消息", "2 号仓库页");
  await app.wait(300);
  await app.screenshot(".nsh/shots/asks-own-light.png");
  await app.press("label:发送");
  await app.wait(400);
  await app.press("提交");
  await app.waitFor("OK", { timeout: 15000 });
  expect(app.texts()).toContain("3 种都不要");
  expect(app.texts()).toContain("购物车, 2 号仓库页");
});
