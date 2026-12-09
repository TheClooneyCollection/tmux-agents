# Public landing page

The approved landing page presents the tmux workspace, agent preview and mission board in English and Chinese, with transparent theme-specific logos, an interactive tour and a sample-data web board. Preserve automatic/light/dark themes, keyboard interaction, install tabs, copy controls and reduced-motion behavior.

Build the static site with Python standard-library tools. Extract the board HTML from the live server source at build time, and inject sample data without starting agents. Publish on GitHub Pages at `https://tmux-agents.clooney.io/` when site or board changes reach `main`. Preparing this workflow does not enable Pages, change repository settings or release the project.
