# Video, audio and podcasts

Video and audio sites go through [yt-dlp](https://github.com/yt-dlp/yt-dlp),
which BDownloader installs on demand (**Settings → Video**, or the **Video
(yt-dlp)** module). ffmpeg is optional: it merges the best video and audio
streams, converts audio, and embeds subtitles, thumbnails and metadata.
Podcast feeds need neither: their episodes are plain HTTP downloads.

Code: `crates/bd-core/src/video.rs`, `crates/bd-core/src/podcast.rs`, and the
checks in `crates/bd-core/src/grabber.rs` (`Grabber::check`).

## Which links are video links

A link added to the link grabber is checked in this order:

1. **Known domains** (`VIDEO_HOSTS` in `video.rs`: YouTube, Vimeo,
   Dailymotion, Twitch, TikTok, SoundCloud, Bandcamp, Mixcloud…) go straight
   to yt-dlp. The list only makes these links faster to recognise; it is not
   the list of supported sites.
2. Hoster links (1fichier, Rapidgator…) and direct files are handled as
   before.
3. A link that opens a **web page**, or that a plain client cannot open, is
   offered to yt-dlp with its generic extractor turned off
   (`--ies default,-generic`). If one of yt-dlp's 1,800 site extractors knows
   it, the link becomes a video. Otherwise the page goes on to the page scan.
   The generic extractor stays off so that an ordinary page with an embedded
   player is not mistaken for a video.
4. A link whose server answers with an RSS or XML type is read as a
   **podcast feed**.

Automatic starts (**Settings → General → Start new links without the link grabber**) only recognise the
known domains; use the link grabber for other sites and for playlists.

## Playlists, albums and channels

yt-dlp is run with `-J --flat-playlist --no-playlist`:

- a link to one video gives its formats, shown in the format picker;
- a link to one video *inside* a playlist (`watch?v=…&list=…`) gives that
  video only;
- a link to a playlist, an album, a set or a channel gives its entries
  without opening each of them. The link is replaced by one package named
  after the playlist, with a line per entry (at most `MAX_PLAYLIST_ENTRIES`,
  1,000). Each entry is then checked like any video link, so each gets its
  own format picker.

## Formats

| Choice | yt-dlp | Needs ffmpeg |
|---|---|---|
| Best quality (video + audio) | `bv*+ba/b` (or `b` without ffmpeg) | for merging |
| N p video + audio | best up to that height | for merging |
| Audio only (original) | `ba[ext=m4a]/ba`, no conversion | no |
| Audio only (MP3 / M4A / Opus) | `ba/b -x --audio-format …` | yes |

Conversions use **Settings → Video → Audio quality for conversions**: best
variable bitrate (`--audio-quality 0`) or a fixed bitrate. Converting never
adds quality: the original stream is the best a site offers. Subtitles are
skipped for audio-only downloads.

## Podcasts

`podcast.rs` reads the feed title and, for each `<item>`, its `<title>` and
`<enclosure>`. Items without an enclosure are skipped. Each episode is saved
under its title plus the extension of its media type, because enclosure links
often end in an opaque id. Feeds are read up to 2 MiB, which covers several
hundred episodes, newest first in most feeds.

## Limits

- Sites protected by DRM (Spotify, Deezer, Netflix, Apple Music…) are not
  supported by yt-dlp and will not be.
- Some sites need to be signed in (private videos, age checks, Instagram
  stories). yt-dlp's error is shown as the link's status.
- When a site changes, yt-dlp usually needs an update: keep **Keep yt-dlp up
  to date** on.

## Adding a site

Nothing to do for a site yt-dlp supports: it is recognised from its page. Add
its domain to `VIDEO_HOSTS` only when it is common enough that skipping the
page check is worth it, and add it to the `knows_more_audio_and_video_sites`
test. A site yt-dlp does not support is best fixed upstream in yt-dlp.
