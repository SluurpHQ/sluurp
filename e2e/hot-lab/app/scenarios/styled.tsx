import styles from "./card.module.css";
import { Count } from "./count.tsx";

export function Styled() {
  return <><span data-v className={styles.mark} /><Count /></>;
}
