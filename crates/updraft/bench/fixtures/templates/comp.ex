defmodule X do
  def render(assigns), do: ~H"""
  <div class={["w-64", @open && "translate-x-0"]}></div>
  """
end
