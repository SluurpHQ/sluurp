import { ListTodoIcon } from "lucide-react"
import { Detail, Link, List, Sidebar, SplitView } from "@/components/sluurp/views"

export const views = {
  "Split view": () => (
    <div className="flex h-[28rem] overflow-hidden rounded-xl border">
      <SplitView>
        <Sidebar>
          <Link to="todos" icon={<ListTodoIcon />} />
        </Sidebar>
        <List search sort="title" />
        <Detail />
      </SplitView>
    </div>
  ),
}
