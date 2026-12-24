// A Codex that first asks whether to trust its folder: its terminal shows
// until it has a conversation, however long that takes, and then that does.
import { expect, test } from "nsh/test";
import { open } from "./open";

test("a conversation begins after the folder is trusted", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("新文件夹", { timeout: 20000 });
  await app.wait(700);
  await app.press("新文件夹");
  // It is not waited for: the question is in the terminal.
  await app.waitFor("label:终端画面", { timeout: 10000 });
  await app.wait(1500);
  expect(app.texts()).not.toContain("正在读取对话…");
  expect(app.accessibility("label:看聊天")).toBe(null);
  await app.press("label:终端画面");
  await app.wait(600);
  await app.submit("label:终端输入");
  await app.wait(1200);
  await app.type("label:终端输入", "hallo");
  await app.submit("label:终端输入");
  await app.waitFor("信任之后的第一句", { timeout: 15000 });
  await app.waitFor("label:看终端");
}, 60000);
