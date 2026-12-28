import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const website = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repository = resolve(website, '..');
const destination = join(website, 'src', 'content', 'docs', 'docs');
const mediaSource = join(repository, 'artifacts', 'video');
const mediaDestination = join(website, 'public', 'media');

const documents = [
  ['user-guide.md', 'User guide', 'Learn Qued’s editing, file, chat, and review workflows.'],
  ['configuration.md', 'Configuration', 'Configure themes, keybindings, models, and custom agents.'],
  ['live-ai.md', 'Live AI, privacy, permissions, and recovery', 'Connect providers while keeping context sharing and file access explicit.'],
  ['releasing.md', 'Releasing Qued', 'Build and publish Qued’s unsigned release archives.'],
];

await mkdir(destination, { recursive: true });

for (const [filename, title, description] of documents) {
  const source = join(repository, 'docs', filename);
  const markdown = await readFile(source, 'utf8');
  const withoutHeading = markdown.replace(/^# .+\r?\n+/, '');
  const frontmatter = `---\ntitle: ${JSON.stringify(title)}\ndescription: ${JSON.stringify(description)}\n---\n\n`;
  await writeFile(join(destination, filename), frontmatter + withoutHeading, 'utf8');
}

const media = [
  'qued-agent-review.png',
  'qued-agent-workflow.gif',
  'qued-agent-workflow.webp',
  'qued-editor.png',
  'qued-git-diff.png',
  'qued-showcase-90s.mp4',
  'qued-teaser-30s.mp4',
];

await mkdir(mediaDestination, { recursive: true });
for (const filename of media) {
  await copyFile(join(mediaSource, filename), join(mediaDestination, filename));
}
