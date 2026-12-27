// What can be done with one message: copied, answered, written again, and a
// part of it chosen.
import { expect, test } from "nsh/test";
import { open } from "./open";

const field = "label:发消息";
const mine = "按钮再高一点，圆角和页面统一。";
const its = "支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。";

const enter = async () => {
  const app = await open("..", { network: "live", colorScheme: "light", clipboard: "x" });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor(mine, { timeout: 20000 });
  await app.wait(700);
  return app;
};
const last = (app: Awaited<ReturnType<typeof enter>>, label: string) => `label:${label} >> nth=${app.count(`label:${label}`) - 1}`;

test("one's own message is copied and written again", async () => {
  const app = await enter();
  // Under the bubble, at its right end.
  const bubble = app.layout(mine)!;
  const sign = app.layout(last(app, "再次编辑"))!;
  expect(sign.y).toBeGreaterThan(bubble.y + bubble.height);
  expect(sign.x + sign.width).toBeGreaterThan(bubble.x + bubble.width - 10);
  await app.press(last(app, "复制"));
  await app.waitUntil(() => app.clipboard() === mine, { timeout: 3000 });
  // What is typed already stays.
  await app.type(field, "先写的");
  await app.press(last(app, "再次编辑"));
  await app.waitUntil(() => app.value(field) === `先写的\n\n${mine}`, { timeout: 3000 });
  await app.clear(field);
}, 60000);

test("all an agent says in a turn is one message, its code goes by itself", async () => {
  const app = await enter();
  // Once for the turn that ended, and not for the one that goes on.
  expect(app.count("label:引用回复")).toBe(1);
  expect(app.layout("label:引用回复")!.y).toBeGreaterThan(app.layout("label:复制代码")!.y);
  const at = app.layout("label:引用回复")!;
  const copies = Array.from({ length: app.count("label:复制") }, (_, n) => `label:复制 >> nth=${n}`);
  await app.press(copies.find((c) => Math.abs(app.layout(c)!.y - at.y) < 2)!);
  await app.waitUntil(() => app.clipboard() !== "x", { timeout: 3000 });
  // Both things it said, without the marks of Markdown.
  expect(app.clipboard()).toContain("我会在银行卡表单上方");
  expect(app.clipboard()).toContain("测试报告是 checkout-report.html");
  expect(app.clipboard()).not.toContain("```");
  await app.press("label:复制代码");
  await app.waitUntil(() => app.clipboard()!.trim() === "const canPay = ApplePaySession?.canMakePayments();", { timeout: 3000 });
  await app.press("label:引用回复");
  await app.waitUntil(() => app.value(field)!.startsWith(`> ${its}\n> 页面在`), { timeout: 3000 });
  // What it came to, only the beginning, and room for the answer.
  expect(app.value(field)).not.toContain("canPay");
  expect(app.value(field)!.endsWith("\n\n")).toBe(true);
  await app.clear(field);
}, 60000);

test("words are chosen on a page of their own", async () => {
  const app = await enter();
  await app.press("label:选择文字");
  await app.waitFor("id:message words", { timeout: 3000 });
  await app.wait(600);
  // Nothing is chosen yet.
  expect(app.count("label:引用选中的文字")).toBe(0);
  await app.press("label:关闭");
  await app.waitUntil(() => app.count("id:message words") === 0, { timeout: 3000 });
}, 60000);
