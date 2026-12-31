# Changelog

## [0.8.5](https://github.com/ImpulseB23/crystoleum/compare/v0.8.4...v0.8.5) (2026-12-31)


### Features

* smaller montage copies ([bc27054](https://github.com/ImpulseB23/crystoleum/commit/bc27054498558bce2ed09eb9300c32d0511dfa7f))

## [0.8.4](https://github.com/ImpulseB23/crystoleum/compare/v0.8.3...v0.8.4) (2026-12-23)


### Features

* update at launch shows its progress ([4f81ed7](https://github.com/ImpulseB23/crystoleum/commit/4f81ed7ad1958ccea4a1cf45544e99a917cb834e))


### Bug Fixes

* esc dismisses the snip when another window has the keyboard ([811439e](https://github.com/ImpulseB23/crystoleum/commit/811439eb06a6af5c6399f27d379929518e597864))

## [0.8.3](https://github.com/ImpulseB23/crystoleum/compare/v0.8.2...v0.8.3) (2026-12-22)


### Features

* clips header stays put, filters survive leaving the page, --quit flag ([55c1cd8](https://github.com/ImpulseB23/crystoleum/commit/55c1cd8ee4ee58e12dad880f6c96ff5700959b22))
* type icon on every clip, details name column keeps its width ([7ff4752](https://github.com/ImpulseB23/crystoleum/commit/7ff4752ee8b5d9f047f0569fe52bcb8e0ff74146))


### Bug Fixes

* log when the window fails to open ([404ff43](https://github.com/ImpulseB23/crystoleum/commit/404ff43e6651a2f4e8b8a9fc0a594a1fe75d0d51))

## [0.8.2](https://github.com/ImpulseB23/crystoleum/compare/v0.8.1...v0.8.2) (2026-12-22)


### Features

* videos and screenshots switch on the clips page ([4dbbc5c](https://github.com/ImpulseB23/crystoleum/commit/4dbbc5c6c9df211ccce7829b782e7f614d37da9c))

## [0.8.1](https://github.com/ImpulseB23/crystoleum/compare/v0.8.0...v0.8.1) (2026-12-14)


### Features

* capture and audio threads scheduled as media, gpu priority raised ([a082637](https://github.com/ImpulseB23/crystoleum/commit/a082637aa724872bb6e0c596b1aa45526b13bcce))
* export dialog with track choice and separate audio files ([5296bb9](https://github.com/ImpulseB23/crystoleum/commit/5296bb9a9f430625e973decf4ac4f523c06f03d4))
* frames are taken on their own thread and queued for the encoder ([127d616](https://github.com/ImpulseB23/crystoleum/commit/127d61635579eee8eeaa83aa85fd410d18d9a021))
* patch notes after an update and in settings ([5c26cf7](https://github.com/ImpulseB23/crystoleum/commit/5c26cf719642186cd93245d7beaef7372e3e0b09))
* split and remove in the editor, with undo ([e45f026](https://github.com/ImpulseB23/crystoleum/commit/e45f02642c23427b3b3f7a6797d546c1cecda799))
* uninstall from settings ([3b5e52b](https://github.com/ImpulseB23/crystoleum/commit/3b5e52b99191fa29b67d81e247514c4808ab9efe))
* updates from the tray, drag carries the whole selection ([c855b31](https://github.com/ImpulseB23/crystoleum/commit/c855b3117fce3e42c6f3ee817665d953fd5030b2))
* **web:** install page, 404 page, shared stylesheet ([6175d78](https://github.com/ImpulseB23/crystoleum/commit/6175d787f2fcffda3de75caafd83a3891d7169af))
* **web:** version under the download button, deploys on push ([7023e02](https://github.com/ImpulseB23/crystoleum/commit/7023e02a63c33995287d44b252ad38ce53b38b78))


### Bug Fixes

* selection toolbar fits narrow windows, less-used actions under more ([a447bc4](https://github.com/ImpulseB23/crystoleum/commit/a447bc43fe3d6e5957a1c79316e689359cdcc393))

## [0.8.0](https://github.com/ImpulseB23/crystoleum/compare/v0.7.0...v0.8.0) (2026-12-13)


### Features

* back-to-back replays join into one clip, montage colours adapt to the footage, clip grid fills the width ([d973ddd](https://github.com/ImpulseB23/crystoleum/commit/d973ddd2b0c84c22e082f1cb006d4e9708225e16))
* export tracks as separate files ([dd1dd11](https://github.com/ImpulseB23/crystoleum/commit/dd1dd111f87de424107ea3c73bacc5977443827d))
* higher automatic bitrate, montage copies at 1080p ([641c73e](https://github.com/ImpulseB23/crystoleum/commit/641c73e074028909e3668f34e6624035ca20b47d))
* hover hints on settings ([90c75f5](https://github.com/ImpulseB23/crystoleum/commit/90c75f574bd1a9c1931bcbf887c40c123a1b5750))
* log file, with a button in settings to find it ([3d7b357](https://github.com/ImpulseB23/crystoleum/commit/3d7b357e5b61eb3347aa8513a76566aec3477830))
* microphone compressor ([91a6956](https://github.com/ImpulseB23/crystoleum/commit/91a69565de8079e58fd40909f3bfe07693c5a7e3))
* microphone echo cancellation ([6756ec5](https://github.com/ImpulseB23/crystoleum/commit/6756ec57e971c7a30c6dbb5cde6186e4357b14b7))
* microphone noise suppression ([d4292fc](https://github.com/ImpulseB23/crystoleum/commit/d4292fc984cc15340ca8ef10419c5aca48dbe54d))
* montage look blends high frame rates again, without sharpening ([8a14414](https://github.com/ImpulseB23/crystoleum/commit/8a14414acdf047cd1f8c36d0bc6258b5e608b38c))
* montage look for shared clips, ffmpeg bundled ([813af0e](https://github.com/ImpulseB23/crystoleum/commit/813af0e8fcb51aa771da7b2361bdc104f6bfdddf))
* montage look in the overlay, tracks can be left out when sharing ([519d30b](https://github.com/ImpulseB23/crystoleum/commit/519d30b705db0f305825750ef15b3e266622177e))
* overlay pages, with a clip gallery and player ([04a1e78](https://github.com/ImpulseB23/crystoleum/commit/04a1e781b2bd32105d08cc3b2cbaa5e58d2e0815))
* overlay slides in, keeps its keys from the game and leaves with it ([431ea3b](https://github.com/ImpulseB23/crystoleum/commit/431ea3bb4744d35dd68e0c5792d9fa5d4f8f724e))
* own tooltips on icon buttons ([4c0d205](https://github.com/ImpulseB23/crystoleum/commit/4c0d2058fa08c64d977fad61c4bb08102401c02c))
* replay buffer folder setting ([3e9de38](https://github.com/ImpulseB23/crystoleum/commit/3e9de3829bd1cdf03aa62277a1d6cd6c8166b79e))
* right-click menus, editing in full screen, player volume ([81df676](https://github.com/ImpulseB23/crystoleum/commit/81df676730060548558c7f057b4ec55e6ccd0e5b))
* separate audio track for every program ([5b6cbf2](https://github.com/ImpulseB23/crystoleum/commit/5b6cbf2bbb935fc1e62a7ff2d5af52e9c94b7ab5))
* several cuts per clip, volume by dragging a track, parts of a track silenced, compressor switch per microphone track ([6cfaeed](https://github.com/ImpulseB23/crystoleum/commit/6cfaeed4efec57c5f3c2b0199f3c6d74405f89fd))
* skip duplicate frames while the screen stands still ([c3fbf2a](https://github.com/ImpulseB23/crystoleum/commit/c3fbf2a471f2ebb7b2e8d157cf52d25f96e9cba1))
* smoother montage blend ([3d402a2](https://github.com/ImpulseB23/crystoleum/commit/3d402a29a1b05b39057a1da72f490b5fd1b5c30d))
* snip, a part of the screen straight to the clipboard ([f66c386](https://github.com/ImpulseB23/crystoleum/commit/f66c38601caa5a97be7ef1611bcfad208cba4dc5))
* statistics drawn inside vulkan games ([4519f80](https://github.com/ImpulseB23/crystoleum/commit/4519f8001931884a6ea56d3156bfd1470979c76a))
* statistics overlay with fps, gpu and capture numbers ([92a7486](https://github.com/ImpulseB23/crystoleum/commit/92a74868b80ec69616e3acb2c40e4b4da366364b))
* stats only show in games ([4fad995](https://github.com/ImpulseB23/crystoleum/commit/4fad9958bb4169affb1d0206814fa0464e48cc47))
* stream deck plugin ([360b7e2](https://github.com/ImpulseB23/crystoleum/commit/360b7e2d9672c74d2db9764d4dfae1f3907512d4))
* video and audio pages in the overlay, mute a program before copying a clip ([f3d5763](https://github.com/ImpulseB23/crystoleum/commit/f3d576387c0e1ca2af375bea13ff33ef3dfe8f1b))
* vulkan layer that draws shared pictures onto a game's frames ([b542894](https://github.com/ImpulseB23/crystoleum/commit/b5428948ed8df0480914a6279c28990eca7ff306))
* **web:** real screenshots and feature sections ([359ca7e](https://github.com/ImpulseB23/crystoleum/commit/359ca7edc806fc812fc5f06722126412354b2952))


### Bug Fixes

* escape leaves full screen after a button was clicked ([c81d55e](https://github.com/ImpulseB23/crystoleum/commit/c81d55ed504e10a065059cca5df6ce56e0ebf1eb))
* microphone only on the left with an audio interface ([05a8fbe](https://github.com/ImpulseB23/crystoleum/commit/05a8fbe5ab8022eef69288bd2acb257de9796b60))
* microphone switches drawn as dots, mixer cut off at three tracks ([d82e07f](https://github.com/ImpulseB23/crystoleum/commit/d82e07f713b0475901ec91785081be4f4ec112a4))
* montage look without the double image, strength slider removed ([b8072cf](https://github.com/ImpulseB23/crystoleum/commit/b8072cfec5cfae67cf867d195cd8b53435e10fef))
* overlay never takes focus, so games don't mute when it opens ([2167163](https://github.com/ImpulseB23/crystoleum/commit/21671633080fecca06aa9331c9eb3a4eb1209553))
* overlay no longer kicks a game out of exclusive fullscreen ([8b178a5](https://github.com/ImpulseB23/crystoleum/commit/8b178a58ff3bc76340ed8615d8d04a2918f69f13))
* select mode closes after copy, delete, join or compress ([6e6851e](https://github.com/ImpulseB23/crystoleum/commit/6e6851e37f311e71f85d186fa2073e12817cdedb))
* share applies cuts, vulkan layer ships in the installer, confirm desktop mute ([3089d41](https://github.com/ImpulseB23/crystoleum/commit/3089d41ae26279470d38741d505f4c9757a30ae7))
* shortcuts work in games that block registered hotkeys ([294ca80](https://github.com/ImpulseB23/crystoleum/commit/294ca80fd3a94a369bd3b159d3518a886d81b3d5))
* snip copies the saved file too, like the copy button ([a807a81](https://github.com/ImpulseB23/crystoleum/commit/a807a81b599d3ce29b8c65c2459ccfc7b11adb02))
* **streamdeck:** plugin died when the app wasn't running yet ([8d4d12f](https://github.com/ImpulseB23/crystoleum/commit/8d4d12fff137a14504d6f011adc3e9c9dca4454a))
* trim, cut and join keep every audio track, shared copies mix them into one ([a8bb84c](https://github.com/ImpulseB23/crystoleum/commit/a8bb84c70acd0ea1c5508e221b19d03bfe86dffd))
* uneven frame pacing on high refresh screens, clip lengths shown like players do ([aa4d086](https://github.com/ImpulseB23/crystoleum/commit/aa4d086930cdc6edda8197d280869d4537c0d3c8))


### Performance

* event-driven per-app audio, update check loop, meter redraws ([5076ea4](https://github.com/ImpulseB23/crystoleum/commit/5076ea4a92772e19d5c542cc2e34ff0556179666))

## [0.7.0](https://github.com/ImpulseB23/crystoleum/compare/v0.6.0...v0.7.0) (2026-12-09)


### Features

* audio track lanes in the player with trimming and waveforms ([a876951](https://github.com/ImpulseB23/crystoleum/commit/a87695128ac850e1cdb0bcf10d57a312d5a853aa))

## [0.6.0](https://github.com/ImpulseB23/crystoleum/compare/v0.5.0...v0.6.0) (2026-12-09)


### Features

* audio mixer in the player, per-track levels and a mixed copy ([091fb60](https://github.com/ImpulseB23/crystoleum/commit/091fb601e7c7a98c6582ca57aa43b91d1e42d274))
* **engine:** mix a clip's sound tracks down to one ([b062754](https://github.com/ImpulseB23/crystoleum/commit/b0627540c3b207ea545a2f4491a0d8e5d332a4db))

## [0.5.0](https://github.com/ImpulseB23/crystoleum/compare/v0.4.0...v0.5.0) (2026-12-09)


### Features

* resolution, frame rate and bitrate dials replace the presets ([9105ee3](https://github.com/ImpulseB23/crystoleum/commit/9105ee3b370ba17f4592e2bc9a3d9102493810c0))

## [0.4.0](https://github.com/ImpulseB23/crystoleum/compare/v0.3.0...v0.4.0) (2026-12-09)


### Features

* full colour detail recording in hevc ([f1d4b0d](https://github.com/ImpulseB23/crystoleum/commit/f1d4b0dc36d66bfc2afea8685c9b8e24b0264c15))
* in-game overlay hook, first step ([ac83c9c](https://github.com/ImpulseB23/crystoleum/commit/ac83c9c574e0025d2e35cefd065df6112a42508e))
* index at the front of shared copies ([d5dc11f](https://github.com/ImpulseB23/crystoleum/commit/d5dc11f18297698ccd90eb2bd634e78d4726e90d))
* presets stop at 60 fps ([4aac5bb](https://github.com/ImpulseB23/crystoleum/commit/4aac5bba890039e2ec3d7ef71d4bb1b2137b1c80))
* ultra records closer to the screen ([be50490](https://github.com/ImpulseB23/crystoleum/commit/be504901fda507cff2670caa1cfb89e9c76a8961))


### Bug Fixes

* capture freezing after a display change ([206f628](https://github.com/ImpulseB23/crystoleum/commit/206f628e8a5cce1d2d4a5661b7e9f47751aed501))

## [0.3.0](https://github.com/ImpulseB23/crystoleum/compare/v0.2.1...v0.3.0) (2026-12-08)


### Features

* first-run tour, game name stays while the overlay is open ([3612da9](https://github.com/ImpulseB23/crystoleum/commit/3612da9053d253a98bc51b8b32170573537ebc77))
* link preview image ([3086db6](https://github.com/ImpulseB23/crystoleum/commit/3086db65041ff50697329b4ef8d2ad9e7941abc7))


### Bug Fixes

* overlay thumbnails open their clip ([640226f](https://github.com/ImpulseB23/crystoleum/commit/640226ff2cbb539d1d6cedd790cb5457761b8a83))

## [0.2.1](https://github.com/ImpulseB23/crystoleum/compare/v0.2.0...v0.2.1) (2026-12-08)


### Bug Fixes

* app froze when opening clips from the overlay with the window closed ([6de45be](https://github.com/ImpulseB23/crystoleum/commit/6de45be5f7aec1024e450031f915e833ae04f7bf))

## [0.2.0](https://github.com/ImpulseB23/crystoleum/compare/v0.1.0...v0.2.0) (2026-12-08)


### Features

* 10-bit recording, smooth game preview, hold the dial to toggle replay ([e9bbed5](https://github.com/ImpulseB23/crystoleum/commit/e9bbed5d7ebb66b9332f6bd5ab5970c0aab6aa6c))
* add games by hand, storage limit, replay kept after a game closes ([d7c734a](https://github.com/ImpulseB23/crystoleum/commit/d7c734aafc8d3c4d061754d9ccbae4cbdf7c1947))
* audio mixer with per-app sources and volumes ([c8b23b2](https://github.com/ImpulseB23/crystoleum/commit/c8b23b2af61d3bb27544cd67021c8e8b47836b9c))
* bookmarks while recording, notifications switch, games tab ordering ([f419f1b](https://github.com/ImpulseB23/crystoleum/commit/f419f1bbfbd2091c5bba246ef66a782bbec304bf))
* capture tab, size estimates, screen-relative presets, plainer labels ([d4dfff2](https://github.com/ImpulseB23/crystoleum/commit/d4dfff2a3db0003834dc13981b5d4b3f8665ec52))
* capture waits for setup, about and reset, fuller first run ([5e421e6](https://github.com/ImpulseB23/crystoleum/commit/5e421e6fa59667866457951ed755dbb37cc99d78))
* clip thumbnails, quality details and custom quality, cli actions ([8da7e71](https://github.com/ImpulseB23/crystoleum/commit/8da7e71a1fba6af5c8d8fa8b06a75a3267420989))
* clip views (large, small, list, details) ([83bd2a9](https://github.com/ImpulseB23/crystoleum/commit/83bd2a997e95d8ec8f1f71107161c3157f1fb53b))
* compress clips in place, thumbnails favour moments with movement ([5441928](https://github.com/ImpulseB23/crystoleum/commit/5441928a6723bb008b0b18d0b97173f77b19bbe9))
* custom title bar, logo mark, state glow ([40cdcb7](https://github.com/ImpulseB23/crystoleum/commit/40cdcb700fed03d4210028758531b62ea0a60b92))
* cut out and join clips, game features switch ([3a7ca25](https://github.com/ImpulseB23/crystoleum/commit/3a7ca252ad98df437c9188c42dcb8a16f8035b95))
* desktop app (tray, settings, hotkeys, clips, toast) ([e88e589](https://github.com/ImpulseB23/crystoleum/commit/e88e589455f51f3f2c7e0fec5d93df775acb4ea4))
* download from share ([f5c0fc3](https://github.com/ImpulseB23/crystoleum/commit/f5c0fc3d2021e0f5d6136ad65e842f98625b4f12))
* drag clips out of the app, simpler share dialog, thumbnail from a quarter before the end ([b594dd3](https://github.com/ImpulseB23/crystoleum/commit/b594dd3f45756dc7a0308eb1cd2b9696bfccdd22))
* edge banner notifications, no hold animation on a tap ([a400544](https://github.com/ImpulseB23/crystoleum/commit/a400544dd1ba1efc749a472067ddba78236c9139))
* **engine:** keep muted desktop audio on a hidden track, swap a clip's sound without re-encoding ([785b9b1](https://github.com/ImpulseB23/crystoleum/commit/785b9b1296dc5458f1fd1f62609a5f74acaf6d49))
* finer replay length steps ([8fbcd93](https://github.com/ImpulseB23/crystoleum/commit/8fbcd93fe30180c0afabd330c5abd7ed4e939282))
* first-launch setup, copy several clips, drag from details view ([2ad8e0a](https://github.com/ImpulseB23/crystoleum/commit/2ad8e0a1cc2570ac42dd814a57f80f01b7d670d1))
* game detection, games source, clips filed by game ([c2bc5a0](https://github.com/ImpulseB23/crystoleum/commit/c2bc5a07c8b69cef050676edad5570dc7d0f4166))
* game icons, one clips toolbar, layout holds its size when the window grows ([5a0f81b](https://github.com/ImpulseB23/crystoleum/commit/5a0f81be73e1f66850130ed6a354f182f4072799))
* game-only capture, game/desktop switch, desktop audio mute ([4143897](https://github.com/ImpulseB23/crystoleum/commit/4143897c3b1e542bc59d234d68d859cb0ee027e7))
* gpu-drawn notifications with a position setting ([a8055d3](https://github.com/ImpulseB23/crystoleum/commit/a8055d35c8ef75372444c68f83784f3b2eb6d0b7))
* hevc and av1 recording ([951cf51](https://github.com/ImpulseB23/crystoleum/commit/951cf51d67999cea5cf09aad30b2cda5ed8e1f92))
* icons ([0516584](https://github.com/ImpulseB23/crystoleum/commit/0516584072107ff6477f9a9cd02b5877580ab778))
* in-app player with trim and share ([3bf14af](https://github.com/ImpulseB23/crystoleum/commit/3bf14aff06b7ebb6330352665c91770876639c8a))
* in-app updater and release automation ([a491e2f](https://github.com/ImpulseB23/crystoleum/commit/a491e2f6ec347dcb57c9a9bb6dcaf59bcc4e4572))
* instant replay buffer ([31c8407](https://github.com/ImpulseB23/crystoleum/commit/31c840721cd1581daf211b3688be9e0b16cf220e))
* keep muted audio works with separate audio tracks ([77cd6cd](https://github.com/ImpulseB23/crystoleum/commit/77cd6cd6e617242eaf49dcf4bdc84512d58b4803))
* keep muted desktop audio for a while and recover it into a clip ([abdcdf1](https://github.com/ImpulseB23/crystoleum/commit/abdcdf17dec551b7a6eb052b203e2316808894da))
* kept audio follows trims, cuts and joins ([c55ab37](https://github.com/ImpulseB23/crystoleum/commit/c55ab37d59fdd8743a289b7d815320bc10323e67))
* live preview of the source ([6cca52f](https://github.com/ImpulseB23/crystoleum/commit/6cca52fc4854d90437701f43a5bd0ac2eb891ffa))
* mute buttons next to screenshot, muted audio shows in confirmations ([71ec684](https://github.com/ImpulseB23/crystoleum/commit/71ec684d46b7a089ad3489a72321f4a4c8d9c7ea))
* never-record list for app audio, a page per game, match kinds ([fa5e4e6](https://github.com/ImpulseB23/crystoleum/commit/fa5e4e686b021406c3f48b0ebc80e118ed0d6198))
* notifications with the dial ring ([06f12ed](https://github.com/ImpulseB23/crystoleum/commit/06f12edb992470cfdd581e6ea29c063b9dffaeb7))
* overlay as a side panel, flat notifications ([9846c21](https://github.com/ImpulseB23/crystoleum/commit/9846c2190eed6646e59bffd65c87ba20139df010))
* overlay panel ([c98b9f4](https://github.com/ImpulseB23/crystoleum/commit/c98b9f49b5b43d00f5092dc5de1e9e4690511ca0))
* own dropdowns, picked thumbnails, hover preview, favourites, search, multi-select, frame step, zoom ([bd6d7ea](https://github.com/ImpulseB23/crystoleum/commit/bd6d7eaa4e5af5cb0a5cbc0a7f64af9c4bf9cf55))
* pause and resume recordings ([71fcea1](https://github.com/ImpulseB23/crystoleum/commit/71fcea1308b60469233ecacc3eaa64d651339069))
* per-app audio sources, mixed track and mic mute ([92ad73e](https://github.com/ImpulseB23/crystoleum/commit/92ad73e14f47741f0b899ca566a9ea52a41b1e43))
* per-game rules, microphone choice, monitor names ([ecac770](https://github.com/ImpulseB23/crystoleum/commit/ecac770a01829088842698c2d8955ba1710081bd))
* presets set resolution and fps only, bitrate follows the picture ([f78575d](https://github.com/ImpulseB23/crystoleum/commit/f78575ddadd186b2e4eb9eb4946737a302d20d0e))
* quality based rate control with a bitrate cap ([392d22e](https://github.com/ImpulseB23/crystoleum/commit/392d22e6ba1c44cd6b59d992d42cf1be8fde9243))
* real full screen in the player ([faa5376](https://github.com/ImpulseB23/crystoleum/commit/faa5376599ed40da26547d795f7de7ba308ea95b))
* record league matches one by one ([3f0e3cd](https://github.com/ImpulseB23/crystoleum/commit/3f0e3cd21fe8c74a235f830fb75dbc7d22d17c98))
* recording engine (wgc capture, gpu convert, nvenc via media foundation) ([734e0ac](https://github.com/ImpulseB23/crystoleum/commit/734e0ac1100f583cc6c1d5a6fa628894fcccc1d3))
* replay buffer on disk ([05950cb](https://github.com/ImpulseB23/crystoleum/commit/05950cb2d66cc044a415f6038b9cd3684e010ab5))
* replay length knob, live length changes, new presets ([937d074](https://github.com/ImpulseB23/crystoleum/commit/937d07437a6d17cb20258016f07e9cb716260f2a))
* right-click and delete key on clips, games sorted by last played ([8eff3f0](https://github.com/ImpulseB23/crystoleum/commit/8eff3f07c57b4f8ff83cd8d26a20f77e52517f3f))
* screenshots ([01ce4d6](https://github.com/ImpulseB23/crystoleum/commit/01ce4d69a5c77b66f22b33eeca90b01766b06f30))
* select mode for clips with select all ([8b0e952](https://github.com/ImpulseB23/crystoleum/commit/8b0e9527868ee2b3cb59507a8272d15f1f8434e1))
* session with replay buffer and recording on one capture ([1536a3c](https://github.com/ImpulseB23/crystoleum/commit/1536a3cfec9265fbee8021f55d67693cf0dfbe8d))
* share a clip under a size limit, high preset stays 1080p ([b2c74e5](https://github.com/ImpulseB23/crystoleum/commit/b2c74e5e0c86437835f802da328fba93884e912e))
* share by compression level, ultra at 120 fps ([657250f](https://github.com/ImpulseB23/crystoleum/commit/657250f2d97f1913fee17d23a1ec0f4d9ac4064a))
* share in av1 for smaller files ([5792e8a](https://github.com/ImpulseB23/crystoleum/commit/5792e8a0cfad7490c8f721b08be72d61f8d48d09))
* share to discord, x and youtube, save as ([c738124](https://github.com/ImpulseB23/crystoleum/commit/c73812417e87fb828bc3058887341462c4d237f9))
* status panel with level meters and free space ([21475f4](https://github.com/ImpulseB23/crystoleum/commit/21475f4273a061e1e0c6cb8b772c56193dec55eb))
* steam library icons for games ([434a14c](https://github.com/ImpulseB23/crystoleum/commit/434a14cd155cda6d931542b58503a40d435d47fd))
* system audio and mic as separate aac tracks ([f1502ec](https://github.com/ImpulseB23/crystoleum/commit/f1502ecbf9a629ba40efb5961fdf6f232bfd4bb1))
* thumbnails pick the best-looking of ten frames ([0048225](https://github.com/ImpulseB23/crystoleum/commit/00482255dc8cfaf2c9953c83d49fc5408c863316))
* website ([ff32ad0](https://github.com/ImpulseB23/crystoleum/commit/ff32ad081839322be50a5cc2b711130088463e69))
* window and monitor sources, replay memory limit, clip rename and delete, first-run fixes, installer ([0a3fb27](https://github.com/ImpulseB23/crystoleum/commit/0a3fb27b62df1606fc066d5b912b93ef114d50a1))


### Bug Fixes

* app freezing when capture restarts ([e353154](https://github.com/ImpulseB23/crystoleum/commit/e3531543def393d49ca00923f39510681e6f8bc0))
* call it muted apps ([c1baced](https://github.com/ImpulseB23/crystoleum/commit/c1bacedafb4e4715e6271b79cc40743163bd48e4))
* clips toolbar stays on one line at any width ([4f2fc9c](https://github.com/ImpulseB23/crystoleum/commit/4f2fc9cfcbba555ebe3f47974469b19b020912aa))
* default shortcuts that don't clash with nvidia ([b6b2620](https://github.com/ImpulseB23/crystoleum/commit/b6b2620e0c6c1d96a14f12df991485361474c180))
* download button never lands on github ([f84f418](https://github.com/ImpulseB23/crystoleum/commit/f84f4185244174596cc37d44f8d628bfb71ece05))
* dropdown arrow spilling out when narrow, search gives way first ([0a79427](https://github.com/ImpulseB23/crystoleum/commit/0a79427a846b02f7c4b0b4fbd233c0f9a1c08bb0))
* even frame timestamps in cut copies ([3c2e5a2](https://github.com/ImpulseB23/crystoleum/commit/3c2e5a207572de02cc8e8b226d3d3ce4049a25d4))
* explain stretched resolution ([4f137b3](https://github.com/ImpulseB23/crystoleum/commit/4f137b316ae1a89b89b4bedd7d559b1e67bc8ba4))
* grainy picture when the player shows a clip smaller than it is ([1b4c70d](https://github.com/ImpulseB23/crystoleum/commit/1b4c70de4ab108ae3152589661dad934ace7e7b6))
* keep sound tracks in file order when reading clips back ([261a7d6](https://github.com/ImpulseB23/crystoleum/commit/261a7d6e0c7c0d666bdf371ed09ce56f7221f8b8))
* league client no longer counts as the game, dial text scales with the dial ([681ebc1](https://github.com/ImpulseB23/crystoleum/commit/681ebc18c5639fa6a0906dcd6c14c7b97355840a))
* muted mic isn't an alarm ([3ae07cc](https://github.com/ImpulseB23/crystoleum/commit/3ae07cc3d5c40f00719f0dd150e0b6cdd15a9ccc))
* only file clips under a game that was on screen; player full screen and stepping ([c4bc94d](https://github.com/ImpulseB23/crystoleum/commit/c4bc94deb6be1333d1c448fa99e8dab2b67402ce))
* preset bitrates were too low for gameplay ([adcf99b](https://github.com/ImpulseB23/crystoleum/commit/adcf99bcd2475595ee830e397ce4ec826ceb9598))
* preset labels wrapping ([f57fbdc](https://github.com/ImpulseB23/crystoleum/commit/f57fbdc1fd69dd261661d28b52f0144b80a30e95))
* selection bar wrapping, tick in list view ([b2e26f0](https://github.com/ImpulseB23/crystoleum/commit/b2e26f01a7d6f14a2528026ae4efc3ad57146e7d))
* side panel no longer squeezes its controls away in a short window ([f3d26df](https://github.com/ImpulseB23/crystoleum/commit/f3d26df45a0a7d6ed1943d2c5ae106588adcf9f4))
* ultra back to 60 fps ([d4dc052](https://github.com/ImpulseB23/crystoleum/commit/d4dc052ab41359f550f1149faf30b3f1f3cf6fc4))
* ultra records 60 fps at a higher bitrate ([9db12f6](https://github.com/ImpulseB23/crystoleum/commit/9db12f6d9a8a92bf9c53b4b1fc760c80b34b3ea2))
