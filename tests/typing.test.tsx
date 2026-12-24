// Control and a letter reach the program, also from an input method that
// would keep the letter as the start of a word. What the terminal shows is
// read from the computer afterwards.
import { test } from "nsh/test";
import { open } from "./open";

test("control and a letter", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  const field = "label:终端输入";
  const line = async (what: string) => {
    await app.type(field, what);
    await app.keyboard.press("enter");
    await app.wait(500);
  };
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("bash", { timeout: 20000 });
  await app.wait(700);
  await app.press("bash >> nth=0");
  await app.wait(1500);
  await app.press("label:终端画面");
  await app.wait(700);
  await line("sleep 91");
  await app.press("label:Control 键");
  await app.type(field, "c");
  await app.wait(400);
  await line("sleep 92");
  await app.press("label:Control 键");
  await app.compose(field, "c");
  await app.wait(400);
  await line("sleep 93");
  await app.press("label:Ctrl+C");
  await app.wait(400);
  // Without control it stays with the input method.
  await app.compose(field, "ni");
  await app.wait(200);
  await app.compose(field, "");
  await line("echo done");
  await app.screenshot(".nsh/shots/typing.png");
});
