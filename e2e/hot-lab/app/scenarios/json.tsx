import words from "./i18n.json";
import { Count } from "./count.tsx";

export function JsonWords() {
  return <><span data-v>{words.word}</span><Count /></>;
}
