# Kits

A kit is one kind of work: building, design, video, marketing, a launch. On
Home, choose a kit and then a job. Ion fills the message box with a request that
already says how to do that work well. What only you know stands in
`[square brackets]`; the first one is selected, so you can start typing. Read
it, change it, send it. Nothing is sent or installed before that.

Ion ships seven, in the order a product is made: **Build, Design, Video,
Marketing, Launch, Automate, Track**.

## Your own kits

A project adds kits as files in `.ion/kits/`, one JSON file each. They come
first on Home, and one with the same name replaces Ion's. Commit them and the
whole team has them.

```json
{
  "name": "Podcast",
  "about": "From a raw recording to a published episode",
  "guide": [
    "Never change the original recording",
    "Show the cut list before you render"
  ],
  "tools": [
    {
      "name": "FFmpeg",
      "command": "ffmpeg",
      "why": "cuts and joins sound",
      "install": {
        "windows": "winget install Gyan.FFmpeg",
        "macos": "brew install ffmpeg",
        "linux": "sudo apt install ffmpeg"
      }
    }
  ],
  "jobs": [
    {
      "title": "Edit an episode",
      "ask": "Edit [file] down to about [length].",
      "needs": ["ffmpeg"]
    }
  ]
}
```

| Field | What it does |
| --- | --- |
| `guide` | Short rules sent along with every job |
| `tools` | Programs the work needs. Ion checks which ones this computer lacks |
| `jobs` | 1 to 12 things to start; `needs` names the tools a job uses, or all of them when left out |

When a program is missing, the request says so and asks the agent to check with
you before installing it. Ion installs nothing itself.

**Your own** on Home asks your agent to write a kit for you from a link or a
description. That is the way to bring in a tool or skill you found: the agent
reads its instructions and licence and writes the file.

A file that cannot be read shows up with a warning; point at it to see why.

## Where results go

Pictures, video, sound, documents and pages an agent makes appear in **Assets**.
Work that needs several steps with checks in between is a
[workflow](workflows.md); work on a schedule is a routine.
