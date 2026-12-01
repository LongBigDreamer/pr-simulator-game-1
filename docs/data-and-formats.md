# データと形式

## 登録地物と局所原点

- 原文: contentが同梱する地物JSONには出典・加工metadataとOSM feature属性を保持する。
- 受理: formatのVenueFeaturesDocumentは1 MiB以下のJSONから共通のfeature pathを読み、schemaと有限なN/E座標、WGS84緯度・経度の範囲を検査する。
- 原点: Wgs84OriginはcamelCaseの緯度・経度を表す。環境文書のLocalNedFrameDocumentは既存の保存形式を使用する。
- 登録: appが発進会場・環境frameとの原点一致を確認してcatalogを保持し、2D地図・地形・構造物の各投影へ同じstorageを提供する。

## 正本と版管理

ゲーム設定・保存記録のcodecは`birdman-game-format`、実行環境・archiveの準備は`birdman-game-app`、filesystem・IndexedDB・ダウンロードはplatform adapterが所有する。runtimeで気象APIやGISサービスへ接続しない。

機体・制御設定・外部制御接続・環境JSONは解析時に先頭のUTF-8 BOMを1個無視し、サイズ制限・保存・SHA-256はBOMを含む原文bytesに適用する。

| 対象 | 現行契約 |
| --- | --- |
| 機体JSON | `AircraftDocument`、schema 5、最大256 KiB |
| 制御設定JSON | `ControllerDocument`、schema 1、最大64 KiB |
| 環境JSON | `EnvironmentDocument`、schema 1、最大8 MiB |
| 飛行記録JSON | 新規schema 13、archiveはschema 6〜13、最大256 MiB |
| 飛行ログCSV | schema 6〜13をそれぞれexport version 3〜10へ投影 |
| Personal Best | 比較方式v5、Rustによるkey再生成・選定 |
| 物理・積分・接触 | physics model 9 |
| 既定機体・scenario | aircraft model 9、catalog 10、scenario 11、controllerはIDと原文SHA-256 |

- 版の正本は実装の公開定義・登録catalogとする。
- JSON schema、物理model、機体、controller、環境、score、比較方式、build来歴は異なる概念であり、独立して保持する。
- 未知の版へ現行値を補完しない。

### 内部DTO

- 合成ownerの入力通知・UI/scene・I/O要求は、同一buildの共有Rustから生成したreadonly TypeScript型を使う。外部保存JSONのschemaと受理契約を区別する。
- live・preparedの`FlightRenderPose`はdomainから直接投影する。Replay cameraも同じ記録sampleから完成poseを投影し、runtimeがsceneへ接続する。
- 描画poseはNED位置、body→NED姿勢、pilot位置、表示時刻、controls、可用性を持つ速度・風を含む。尾翼の描画metadataは登録機体のpivotから導出し、未知機体は型付きの不在理由を返す。
- 生成schemaはtoolsの実Rust/WASM接続試験で検査する。WASM adapterは単一runtimeの完成出力を生成DTOとして返す。

## assetの登録・出典・利用条件

- ゲーム固有の画像、音声、model、shader、binaryは`assets/`へ置き、`assets/manifest.toml`へpath、SHA-256、source、source version、license、license URL、attribution、加工条件を登録する。
- 入力snapshotと配布生成物のhashを区別する。
- 生データを配布物へ無条件に含めない。

再生成処理は、取得、範囲切り出し、座標・標高基準の整理、NED変換、LOD生成、量子化・圧縮、hash作成からなる。source version、tool version、パラメータ、原点を保存し、観測値・導出値・仮定・ゲーム調整を区別する。

- `web/public`は空とし、`web/src`にはコード・HTML・CSSを置く。
- Viteのmodule import、`new URL(..., import.meta.url)`、HTML resource属性、CSS `url()`、`?url`・`?raw`を登録assetと照合する。
- 静的な一般の`new URL()`も拡張子にかかわらず検査し、動的asset URLは登録IDから解決する。
- Worker/SharedWorkerへ直接渡すJS/TS source URLはmodule参照として扱う。

- HTMLの`src`・`href`・`poster`は単一URL、`srcset`・`imagesrcset`は候補ごとに検査する。
- CSS `image-set()`は対応する登録検査を実装するまで使用しない。
- data URL化する小容量assetにも元ファイルの登録を要求する。
- 依存package内のassetはそのpackageの利用条件で管理する。

- manifest検査は存在、hash、重複、登録経路を確認する。
- 利用許諾そのものの証明にはならない。
- 法的な表示文と個別条件は[第三者データ](../THIRD_PARTY_DATA.md)、配布への同梱は[nativeガイド](native-guide.md)に定める。

### Native同梱Web

- 配布: 同じソースから生成したWeb成果物を1回用意し、通常Nativeと管理サーバーを含む6構成の各archiveへ`web/`として同梱する。公開Pagesも同じ相対baseのビルド設定を使用する。
- 固定ソース: versioned配布は、追跡済み・未追跡のソース変更がないチェックアウトの完全なHEADを使用する。CIの生成物とダウンロード成果物は`target/`と`web/dist/`へ配置する。
- Native来歴: `BUILD-INFO.json` schema 2は完全なsource SHA、application契約SHA-256、Cargo.lock、toolchain、各実行ファイルの名前・feature・SHA-256・CPU起動結果を持つ。
- Web manifest: `web-bundle-manifest.json` schema 1は`source_sha`、`contract_sha256`、各ファイルの正規相対path・size・SHA-256・content_typeを持つ。manifest自身のSHA-256をHTTP bootstrapと配布metadataが保持する。
- 契約指紋: runtimeが生成するplatform・observation・output・font probe／metricsのcanonical JSON schemaをSHA-256へ入力する。接続時にはWebSocketプロトコル版と完全なsource SHAも照合する。
- 容量: manifestは1 MiB、ファイル数は256、各ファイルは32 MiB、合計は128 MiBを上限とする。
- 配信: hostが開始時に版と全ファイルを検証して不変bytesへ保持し、manifestにあるURIだけを応答する。`/`は`index.html`、`/api/host`と`/api/session/ws`はhostの動的なHTTP／WebSocket境界である。
- キャッシュ: 実bytesの完全なSHA-256を名前に持つassetだけをimmutableとし、index・manifest・その他のファイルは`no-store`を使用する。
- 利用条件: WebのWASM依存noticeとNative／server-uiの依存noticeを、それぞれの実際の依存graphから生成して配布する。

## 地理・景観データ

### 原点と発進台

- 発進原点はWGS84緯度35.294075°、経度136.254448°である。
- 発進台は幅12 m、奥行20 m、前縁の水面上高10 m、北西向き、北西側へ3.5°下がる長方形で近似する。
- 寸法・傾斜は利用者提供の概数であり、GISの実測値と区別する。

### 登録asset

| asset | 入力と用途 |
| --- | --- |
| `biwa-shoreline.json` | OpenStreetMapの琵琶湖relation 63499、version 111、snapshot `2025-08-14T09:30:32Z`の湖岸と島輪郭。発進地点付近2 m、遠景20 m、島8 mの許容差で簡略化する |
| `biwa-analysis-map.json` | 原点を中心とする3 km四方のAnalysis用湖岸線。遠い島によって飛行軌跡が過度に縮小しない表示範囲を持つ |
| `biwa-land-mask.json` | 同じOSM輪郭からAW3D30格子点へ生成した陸水判定。標高は含めず、OSM由来の派生データとして分離する |
| `biwa-venue-features.json` | 原点周辺3 km四方のOSM map API snapshotから抽出した砂浜、樹林、tree row、桟橋・岸壁・防波堤 |
| `biwa-terrain.json` | AW3D30を主入力とし、欠損陸域だけCopernicus DEMで補完した描画専用標高 |

- 3D用の島輪郭は沖島・多景島・竹生島・オコノ洲を含む17輪である。
- 竹生島の表示名はinner ring内のway 183556759の位置から識別する。
- 外周切出し範囲、入力hash、加工条件はasset内のmetadataに保持する。

Analysis用の発進台・湖岸・望遠camera点はOSMとAW3D30に基づく試作位置である。望遠高度80 mは地形遮蔽を避ける表示調整であり、測量値ではない。

- OSM地物は局所APIに存在しない場合やbbox端でwayが分割される場合に欠落しうる。
- タグ分類は樹種、砂質、構造物の高さ・現況を保証しない。
- 桟橋等の幅・高さは表示用の概算とする。
- DSMに含まれる樹冠へ樹林高さを再加算しない。

### 標高と描画解像度

主入力はJAXA Earth APIの`JAXA.EORC_ALOS.PRISM_AW3D30.v3.2_global`、2021-02 collection、E135-N35・E136-N35である。mask 0の有効AW3D30とmask 12のPRISM DSMを優先し、mask 4の国土地理院DEMを含む他の補完区分は採用しない。

| 範囲 | 描画格子 |
| --- | --- |
| 広域 | 300 m |
| 原点を含む12.06 km四方と主要4島 | 30 m |
| OSM woodland属性を持つ小島 | 10 mの再サンプリング |
| 対岸4峰 | 90 m |

- 30 m近景格子は外周1,800 mで広域の三角形面へ接続する。
- 格子間隔は描画頂点の間隔である。
- 10 m再サンプリングは、元の30 m DSMの精度を10 mへ高める処理ではない。

- AW3D30に値がない陸上点だけ、Copernicus DEM GLO-30 Public COGのN35-E135・N35-E136で補完する。
- 水域の欠損は補完しない。
- CopernicusはEGM2008、AW3D30はEGM96を標高基準とする。
- 重複陸上8,828標本の差の中央値−0.325 mに基づき、補完値へ+0.3 mを加える。
- これは局所的な表示位置合わせであり、測地基準変換・現地較正と区別する。

- 水面相対高の生成にはB.S.L. 0 = T.P. +84.371 mを差し引く。
- EGM96からT.P.への測地基準変換は実施していない。
- この標高は景観用であり、測量・航行・物理高度に使用しない。

- 多景島・オコノ洲では、OSM輪郭内の有効陸上DSM標本を使い、元格子の半間隔へ最大4点の逆距離加重で補間する。
- 多景島の深緑の変化はart directionであり、植生観測値ではない。
- 沖の白石4岩のうち最高14 mは[高島市の案内](https://www.city.takashima.lg.jp/kanko_bunka_sports/kanko_tokusan_rekishi_bunkazai/3/4633.html)を描画上限に用い、他の高さは輪郭面積から推定する。
- これらの補間・岩礁形状をcollisionへ用いない。

### 出典と帰属

- OSM加工データはODbL 1.0として扱い、© OpenStreetMap contributorsと[著作権・ライセンス](https://www.openstreetmap.org/copyright)を表示する。
- AW3D30は「AW3D30 (JAXA)」を表示する。[製品説明](https://www.eorc.jaxa.jp/ALOS/en/aw3d30/aw3d30v3.2_product_e_e1.2.pdf)と[JAXA研究データ利用条件](https://earth.jaxa.jp/en/data/policy/)に従い、商用利用時の事前通知を含む条件を確認する。
- Copernicusの帰属・改変通知・免責は[第三者データ](../THIRD_PARTY_DATA.md)の全文を保持する。[公式データ説明](https://dataspace.copernicus.eu/explore-data/data-collections/copernicus-contributing-missions/collections-description/COP-DEM)を参照する。

## 機体形状データの区分

- 主翼span 20.863 mは提供図面の値である。root chord 1.13 m、tip chord 0.38 mや輪郭の一部は図面比率からの推定である。
- 構造形状は機体JSONのFRD座標・SI単位を正本とし、共有f64形状から表示meshと物理polytopeを導出する。材質と描画用samplingは表示側で扱う。
- 物理接触は採用した曲げ係数・尾翼角によるpolytopeの全頂点から静水面に対する支持量を求める。連続翼型・細径材の形状近似と、可動尾翼・曲げ変形の時間離散化は別の評価対象である。
- 垂直尾翼のquarter-chordはFRD x = −3.6 mとする。下端から回転軸への可動支持材と、回転軸から主ブーム有限線分の最近接点への固定支持材を共有生成し、表示と接触へ同じ形状を渡す。支持材の半径は機体JSONの`tail_support_radius_m`に明示した0.012 mの合成寸法であり、強度の実証値ではない。
- 主翼たわみは機体JSONの全質量・重力・曲げ剛性・基準対気速度を用いる重量支持の片持ち梁モデルである。区間開始時の対気速度から0.3〜1.6の係数を採用し、接触・表示・記録へ同じ値を渡す。
- 空力・質量・慣性・制御の実行規則は[飛行力学](flight-dynamics.md)と[飛行制御](flight-control.md)に定める。

## 機体JSON

- 作成案内: 書き手向けの作成手順とフィールドリファレンスは[機体JSON作成ガイド](aircraft-json-guide.md)に置く。本節は開発者向けの規則を定める。
- 選択: 共有appが検証済み定義と原文bytesを所有し、物理・接触・mesh・cameraへ同じ定義を渡す。入力上限は256 KiBである。
- 保存: 原文bytesをWebのlocalStorageキー`tokutori.pr-simulator-game-1.aircraft`、Nativeの利用者設定ディレクトリ`birdman-game/aircraft.json`へ保存する。保存成功後に選択を確定し、起動時に原文を再検証する。
- 識別: `configuration_id`と原文bytesのSHA-256を併用する。空白・キー順の変更も別の原文identityとなる。hashは読込時の導出値であり、設定文書の包みを追加しない。
- 回復: 保存文書の検証に失敗した場合は既定機体を使用し、理由と明示削除操作を表示する。利用者が削除するまで保存原文を保持する。

- `AircraftDocument`は機体ID・モデル版、機体質量と慣性、パイロット質量と移動制限、主翼・水平尾翼・垂直尾翼、全機静特性、構造外形、トリム条件を保持する。
- 座標は機体固定のFRD、寸法はSI単位とする。各翼の四分の一翼弦点・翼弦長から平面形と上反角を表し、空力の参照面積・スパン・平均空力翼弦を同じ主翼から導出する。
- 機体CGは`mass.airframe_center_of_mass_frd_m`でdatum OからのFRD座標を指定する。慣性はdatumまわりで与え、平行軸換算後のCG慣性も物理整合性を検査する。
- 各sectionの`twist_rad`はsweepを含む3D quarter-chord接線まわりの右手系回転であり、空力・接触・表示の導出で共有する。station接線は端点で片側secant、内部で前後stationの中心secantを正規化し、station間は両接線の正規化線型補間を用いる。
- twistの正方向は増加span方向の右手系とし、水平翼では前縁上げ、垂直尾翼では前縁右向きに対応する。mirror翼は左右同じtwistを与え、ゼロは既存station-plane loftと一致する。
- 尾翼の`actuator`は`incidence_bounds_rad`と`maximum_slew_rad_per_second`を保持する。区間は幾何neutralからのdeltaゼロを含み、controllerの使用限界を経た要求を最後に機械stopと軸別速度へ制限する。
- JSONの構文・型・未知fieldは入場時に検査し、デコード後の独立したsemantic問題をcode・JSON pointer・入力値・成立条件の一覧として返す。
- 版の識別: byte上限内のUTF-8 JSON objectから宣言版を先に読み、現行schemaだけを構造decodeへ進める。版不一致は`UnsupportedSchemaVersion`と`/schema_version`の型付き診断、UTF-8・構文・宣言版の型・重複・欠落の不正は`InvalidJson`で拒否する。
- 構造定義は主桁の端点・半径・曲げ剛性、コックピット断面、パイロット視点と、`members`の主翼・尾翼rib/foam・stringer・cockpit frame・rimの寸法と配置を保持する。
- `format::AircraftDocument`は文書の構造・有限値・物理値域を検証する。`content::AircraftDefinition`は空力stripの対称性・構造支持点の生成・主翼たわみの定義域・トリム解の成立まで検証し、準備済みstorageを公開する。
- `content::AircraftDefinition`は文書と変換済みの質量・section・strip・静特性・中立構造支持点を所有する。借用した荷重モデルと構造形状の寿命はこのstorageと結び付く。
- `content::playable_aircraft()`は`assets/aircraft/playable-glider-v7.json`を読み込む。主翼の33断面は24.907 mのスパン、テーパー、二つの上反角変化点を持ち、同じ区分線型形状から参照寸法を求める。
- stripの指定境界とsection境界の和集合で荷重評価点を生成する。各点の面積・作用位置・局所フレームは、その区間の幾何から導出する。
- `AircraftShape`は同じsectionの四分の一翼弦点と翼弦長を区分線型補間する。翼・水平尾翼の翼型はbody XZ、垂直尾翼はbody XYで閉じた前縁・後縁を持つ。コックピットは断面間の区分線型補間と指定指数の超楕円、主桁は指定端点・半径を使う。
- 中立支持点は全section knotの翼型、全コックピット断面、全構造材の共有頂点から導出する。既定は翼弦方向32分割・管周方向24分割で、材料の被覆率と空力stripの分割から独立する。sceneは同じ管の周方向位相と三角形を描画する。
- 円管の連続円周に対する24角形の支持高さ近似誤差は半径$r$に対し$r(1-\cos(\pi/24))$以下であり、半径75 mmの主桁では約0.642 mmとなる。接触と表示の有限polytope一致は、この連続形状への近似と分けて評価する。
- 主翼管は端点の曲げと中立frameからの最小回転、主翼foamは中央stationの変位、尾翼部材は物理pivotまわりの剛体回転を使用する。固定順bufferに同じ採用入力を適用する。
- 全階層で未知fieldを拒否する。断面・strip境界・静特性行・各部材の分割は最大128、導出部材は合計512件を上限とし、有限値、正の寸法、順序、対称性、補間範囲を検証する。
- `cargo run -p birdman-game-cli --locked -- validate-aircraft <path>`は外部ファイルを`AircraftDefinition`として準備し、実行時と同じ形状・空力・トリムの検査を行う。
- 定常滑空の成立性は`SteadyGlideTrim`が質量モデル・静特性・指定条件から解く。パイロットの上下位置と静特性の参照点を含め、合成重心まわりの力・モーメントの釣合を確認する。

## controller JSON

- 文書: `ControllerDocument`のschema 1と64 KiB上限を使い、全階層の未知fieldを拒否する。合法テンプレート、PID、使用上限、Shared authority、迎角保護の型と単位は[飛行制御](flight-control.md)に定める。
- 検証: 構文・型・schema違反と、独立した意味違反を分ける。意味違反はcode・JSON path・値・期待条件を集約し、pair違反には機体側のpath・値も付ける。共通UI・CLI・viewerは同じformatterを使う。
- 準備: appが選択機体の実trimとcontrollerを組み合わせる。文書単独で有効な候補の保存・選択と、pairによる開始認可を分け、読込順にかかわらず最新pairを評価する。
- 保存: 既存StorageOwnerがAircraft／Controller／ControllerExecutionの閉じた3種のslotを所有する。各slotのbyte上限・decoder・保存先を区別し、文書種・request ID・選択元identityが一致する保存完了だけをcommitする。
- 原文: 両adapterはfile・保存領域から取得したbytesをRustへ通知する。検証済み原文をそのまま保存し、IDと原文SHA-256を記録identityへ接続する。
- CLI: `validate-controller <path>`は文書単独、`validate-controller <path> <aircraft-path>`は実trimを含むpairを検査する。

## 外部controller実行契約

- 選択元: ControllerExecution slotは組込み設定JSONと独立し、Wasm原文（最大1 MiB）またはNative接続JSON（schema 1、最大64 KiB）を保持する。descriptorは原文SHA-256、設定原文、要求mode、ABI版、resource policyを封印し、記録のcore execution identityと照合する。
- Wasm: imports 0、startなし、ABI 1と4 export（`memory`、`controller_abi_version() -> i32`、`controller_buffer() -> i32`、`controller_exchange(i32) -> i32`）を要求する。bufferはrequest 2048 Bとresponse 2048 Bの連続領域である。
- 実行上限: memory 2 MiB、table 4096要素、stack 256 KiB、呼出深度128。Init後のmemory/table拡張を拒否する。fuelはInit 2,000,000、Evaluate 200,000、Accepted 100,000、Finish 50,000とする。reference-typesはRust/LLVMの標準call_indirect encodingに対応し、host importを追加しない。
- Native接続: SITLは実行program・arguments・識別名・version・期待binary SHA-256、HITLはserial port・正のbaud・hardware/firmware識別を保持する。serialの各frameにはCRC32C 4 Bを付け、stdioはABI frameだけを交換する。相関・期限・候補採用は共有ownerが認可する。

| 交換 | request全長 | 成功response全長 | 内容 |
| --- | ---: | ---: | --- |
| Init | 648 B | 64 B | controller設定と実機体のtrim・hardware上限 |
| Evaluate | 408 B | 80 B | 40個の観測値とvalid mask、最終水平・垂直尾翼要求角 |
| Accepted | 144 B | 64 B | 実採用時間、要求・構造制限・実角、阻害mask |
| Finish | 160 B | 64 B | 終端時刻・実角・最初のfaultと採用sequence |

- header: 各全長には64 Bの共通headerを含む。magic・ABI・enum・全長、generation・sequence・descriptor identity、方向別response長を先に認可し、statusと有限payloadを検査する。別sequenceの非有限応答もUnauthorizedとして拒否する。
- 採用種別: Full=0、PartialTerminal=1、ExistingBoundary=2、AppliedBoundary=3、CancelledCandidate=4。ExistingBoundaryと取消は未採用候補をcanonical 0とし、実actuator角と確定時刻を保持する。AppliedBoundaryは0秒の採用済みcontrolを保持する。
- HITL期限: Init準備は5秒以内とする。実初期状態でEvaluate→取消Accepted/ACKを1回実測し、物理tick・actuator・記録を進めず、同じgeneration/sequence履歴のまま10 ms以内の定常交換を確認する。飛行中はEvaluateとAccepted ACKを同じ100 Hz区間の絶対期限で監視する。
- 通信量: 1区間は696 BのABIと4本のCRC、合計712 Bである。8N1の物理UARTは115200 baudで61.81 ms、921600 baudで7.73 msを要する。USB CDCのnominal baudと実転送速度は区別し、準備実測と飛行中の期限監視で適合を判定する。

## 環境JSON

### 境界と風場

- schema 1は風・波・空・local frame・出典を検証する。
- JSONは最大8 MiB、風標本は65,536件、各説明はUTF-8で2,048 byte、出典・月統計・各source参照はそれぞれ16件以内とする。
- 配列は上限を超える要素をstorageへ追加する前に拒否する。
- JSON escapeを含むencode結果も入力上限内へ制限する。

- `ScenarioModelCatalog::resolve`でcatalog、scenario、aircraft、environmentのversionとWeatherを完全照合する。
- scenario IDを配列indexへ算術変換しない。
- 現在の登録環境はCalm 1、Mild 2、Challenging 4、NearLimit 5、Typical 6である。
- Typicalは登録格子、他は登録済みの一様風presetを用いる。

- `local_frame`はWGS84原点と水面基準を持つ。
- NEDのdown=0は固定水面、負のdownは水面上である。
- `wind_grid`はnorth/east/down順のorigin、正のspacing、各軸2点以上のcountを持ち、indexは`(down * east_count + east) * north_count + north`である。
- 速度は空気が向かうNED方向のm/sとする。
- 気象の「吹いてくる風向」から生成する際は水平符号を反転し、鉛直流もdown正とする。

- 構築時に有限座標・速度、件数、表現可能な上端、代表地点のcoverageを検査する。
- ownedな格子storageを一度構築し、coreのWindFieldが借用する。
- 閉区間補間と範囲外エラーを保持する。
- 実scenarioがRK4途中の機体位置と全空力評価点を覆うことは統合試験で確認する。

代表風は位置と水面上高度を明示する。一地点の値を全格子の風として表示しない。

### 根拠と描画条件

- local frame、wind grid、waves、skyの各provenanceを必須とし、`observed`・`derived`・`assumed`・`game_tuned`を排他的に区分する。
- 導出元のsource indexと仮定の説明を検証する。
- sourceにはURL、version、入力SHA-256小文字64桁、利用条件、帰属・加工表示を持たせる。
- codecはURLへ通信しない。
- 生成物hashはmanifestへ置き、JSON内へ自己参照hashを作らない。

- Typicalの観測anchorは、気象庁[彦根・1991–2020年平年値](https://www.data.jma.go.jp/stats/etrn/view/nml_sfc_ym.php?block_no=47761&day=29&month=12&prec_no=60&view=a3s&year=)の7月平均風速2.5 m/s・最多風向北西である。
- 月平均scalarと最多風向は、湖上の瞬間ベクトル・飛行高度の風・全期間の卓越風を保証しない。
- 月統計は格子の平均風と別に保存する。

- [Endoh et al.](https://www.jstage.jst.go.jp/article/rikusui1931/56/4/56_4_269/_article)と[Edagawa](https://www.jstage.jst.go.jp/article/grj1984a/65/10/65_10_735/_article/-char/en)は湖上風の非一様性・局地風の質的根拠とする。
- 要旨や別条件の事例からゲーム領域の数値勾配、Typical、NearLimitを直接復元しない。
- Calm等の強度、湖上勾配、鉛直流、高度補正、持続性は観測と区別して記録する。
- 気象庁の加工データは[利用規約](https://www.jma.go.jp/jma/kishou/info/coment.html)に基づく出典・加工表示を保持する。

- 波は履歴、fetch、detail、seedを持つ描画条件である。
- 風速は60 m/s以下、fetchは正で50 km以下、detailは正で3以下とする。
- 物理接触面は変更しない。
- 空は北0°・時計回りの方位、±90°の太陽高度、0–1の雲量、非負の雲底、正で有限の視程を持ち、飛行中は固定する。

### 環境資源の準備

- 合成ownerは登録identityを解決し、波・天空・照明・会場の完成資源を既存の準備要求でadapterへ渡す。
- Titleは展示、Setupは選択preview、BriefingからResultは封印済み環境、Replayは対象record/archive、Attractはdemoの環境を参照する。
- 全登録気象は既存の琵琶湖documentの天空・座標系とその仮定を継承し、気象固有の物理風・波を使用する。保存記録の原JSON・identity・PB keyを保持し、描画条件は現在の登録providerで解決する。

- 資源producerは名称、identity、hash、local frame、格子範囲、代表風、波・空・月統計・出典を登録providerから取得する。全風格子は共有Rustが保持する。
- 未登録identityはUnavailableとして元identityと原因を保持する。

- 登録環境の準備成功・失敗は共有OnceLockへ保持し、metadataと物理WindFieldは同じowned storageを使う。
- 64bit seedは境界でlow/highのu32へ分割する。
- 共有Rustが要求IDを発行し、sessionと照合して完了を認可する。adapterは要求された実I/Oを実行し、その完了を通知する。

- `asset_bytes`の環境JSON hashと、preset実装等の`source_fingerprint`を区別する。
- 前者は特定assetの識別、後者はbuild来歴である。
- source hashは比較条件と独立したbuild来歴として保持する。
- 環境定義の有無とrendererでの適用成功も別の観測として扱う。

## 飛行記録とログ出力

### 所有・容量・時刻

- FlightRecordはResult、Analysis、Replay、Attractの共通の正本である。
- coreがsample追加、確定、集計、補間を所有する。
- 記録は飛行時間に応じて伸長し、tick数の上限を設けない。確保失敗はCapacityExceededとして返し、飛行をFatalSimulationErrorで確定する。
- 記録を循環上書きしたり、容量不足でphysicsを間引いたりしない。
- schema 12以前のheaderは設定した最大tick数を保持し、その値と4,001件のsample上限を検証する。schema 13のheaderは最大tick数を持たない。

- 初期sampleはtick 0であり、以降は成功した各固定tickを保存する。
- input kは区間k→k+1へ適用する。
- 時刻は整数tickとfractionで保持し、f64の反復加算を正本にしない。
- 位置・速度はNED、角速度はFRD、quaternionはbody→NED、すべてf64とする。
- 機体datumと合成重心のtelemetryを区別する。

- 接触は全登録点の最早fractionを採用する。
- 位置・速度・角速度・pilot状態と最短経路quaternion補間を同じ瞬間へ揃え、record、Result、score、表示へ同じ終端sampleを渡す。
- 正のfractionでは区間中に保持した尾翼角・曲げ係数・入力を使う。
- 整数時刻では、既存形状による接触と新しい変形・尾翼角の採用直後の接触を区別する。前者は既存の値を保持し、後者は新しい値をfinalizationの`boundary_event`へ保存する。
- 同時刻eventは既存sample列を保持し、終端queryで採用済みの尾翼角・入力・曲げ係数・尾翼荷重を投影する。時刻・body状態・telemetryは末尾sampleを正本とする。
- 境界eventの採用時刻は最大tick未満の整数時刻とする。
- 失敗tickの未来状態を露出しない。

- tail controlsには保持取付角、直前区間の任意input、pilot目標、正規化操縦要求、Manual/FBW/混合の実適用値を保存する。
- 初期inputはNoneである。
- 閲覧時にFBWや入力を再計算しない。

- finalizationはcomplete/interrupted/failed、終了理由、最後の有効tick/fraction、score、元failureを一度だけ確定する。
- 型付きfailureのsite・stage・causeを保持し、情報欠落へ架空の診断を補わない。
- 有効sampleがない初期化失敗はrecord unavailableとする。

### codecとJSON

- 現行codecはschema 6・7・8・9・10・11・12を受理する。
- schema 7は全sampleの有限な`wing_bending_factor`を要求し、同時刻の採用値は任意の終端`boundary_event`に保持する。
- schema 6は曲げ係数の未記録状態を保持する。旧schema 6・7は尾翼荷重を未収録として読み込み、保存原文を保持する。
- schema 8は各sampleの水平・垂直尾翼の荷重を保持する。各面の値は機体FRD軸の力とdatumまわりのモーメントであり、面が存在しない場合はnullとする。同時刻の採用値は終端`boundary_event`に保持する。
- schema 9は機体の`configuration_id`と原文JSONのSHA-256を保持する。
- schema 10はcontrollerのIDと原文SHA-256、coreの固定長controller identity、封印した実効ControlModeを保持する。schema 10の実効modeは組込みcontrollerの実行条件として復元する。
- schema 11はBuiltIn/External execution、要求modeと最終hardware採用を区分する。外部実角はsample/boundaryのphysical incidence一箇所に保存し、要求・構造制限・阻害情報と最初のfaultを別に保持する。
- schema 12は各sampleへ全機抗力内訳（誘導抗力と形状抗力、単位N）を保持し、同時刻の採用値は終端`boundary_event`に保持する。定義は[飛行力学](flight-dynamics.md)の抗力内訳に従う。通常飛行とAttractはschema 12を生成する。
- 旧記録は原文と既存keyを保持して閲覧する。SHA未収録の記録は既存の登録機体ID・model versionに対応し、選択中の原文SHAが実際の同梱機体と一致する場合に映像を再生できる。
- 未対応データを通知して元の保存内容を保持する。
- 破損、未知field、非有限値、非単位quaternion、時刻・header不整合と、schemaに対応しない係数・eventの組合せを拒否する。
- 任意のidentity metadataには後述の未知raw保持規則を適用する。
- 数値のround-tripは`serde_json`の`float_roundtrip`を使用する。

- live記録は共有producerがdocumentへ変換し、保存archiveは取得したJSON原文を保持する。
- JSON exportは解決済み条件と来歴を含む完全な記録である。
- 保存されていない情報を現行buildから補完しない。

### CSV version 3/4/5/6/7/8/9

- CSVは初期・全成功tick・fractional terminalを省略せず、位置、速度、姿勢、角速度、pilot状態、入力、actuator、風、telemetry、終了情報等を出力する。
- 列名に単位を明示し、f64のround-trip表現を使う。
- 未提供値は空欄とし、ID・構造化診断は`_json`列へ格納する。
- version 4は`row_kind`と`wing_bending_factor`を加える。通常sample列の後に同時刻の採用eventを`boundary_event`行として出力し、version 3は従来の列構成を保持する。
- version 5は水平・垂直尾翼それぞれの機体FRD力3成分（N）とdatumまわりのモーメント3成分（N·m）を追加する。各列は記録した同時刻の荷重を出力する。
- version 6は`aircraft_source_sha256`を追加し、同じ申告機体IDの原文を区別する。
- version 7は`controller_source_sha256`・`control_mode`・`effective_feedback_authority`を追加し、封印した実効値を出力する。
- version 8はexecution kind・要求mode・最初のcontroller fault、外部要求角・構造制限角・阻害maskを追加する。実角は既存physical incidence列を正本とし、架空のManual/FBW値を外部reportへ補わない。
- version 9は`induced_drag_n`・`profile_drag_n`を追加し、各sampleの抗力内訳を出力する。

- 加速度は保存済みNED速度、FRD角速度、pilot相対速度の有限差分による派生値である。
- 内点は不等間隔3点、端点は2点の割線を用い、methodとstencil時刻を出力する。
- これはspecific force、荷重、合成重心加速度、Euler角の二階微分を表さない。
- 標本不足・不正間隔・非有限推定は状態名を出し、NaN/∞で埋めない。
- 同時刻event行の加速度は空欄とし、状態を`same_time_boundary`とする。有限差分は時刻が増加する通常sample列へ適用する。

- 比較metadataは状態・有界な方式番号・既知build来歴のscalar列へ投影する。
- 未知rawと完全なcontroller条件はJSONに保持し、各sampleへ反復しない。
- rustc・target・profileは最大256 byteの既知値をJSON文字列化した`_json`列とし、CSV引用処理とは分離する。
- 外部記録の先頭記号を表計算の数式として出力しない。

### scoreとtelemetry

- 対気速度は合成重心の対地速度から同地点の風を引いた3D normである。
- 対地速度も3D normとし、高度は重心の`-down`である。
- CG迎角は診断値であり、主翼局所迎角と同一視しない。

- score definition 1の飛距離は、発進datumから終端datumまでの水平変位を発進courseへ符号付き投影した距離である。
- 軌跡長、直線変位norm、最大到達距離を混同しない。
- 最大値の集計は保存sampleの最大であり、連続軌道の極値を保証しない。

- course方向は`(cos ψ₀, sin ψ₀)`、右方向は`(-sin ψ₀, cos ψ₀)`とする。
- 風のcourse成分は追風正である。
- 横変位には操縦・姿勢等も寄与するため、全横変位を風だけの結果と解釈しない。

## Personal Bestと保存

### 比較方式v6

Personal BestはcompleteなWaterContact、score、現行physics/score version、既知の解決済み条件、有効canonical keyを要求する。共有`TailPersonalBestSelection`が比較を所有し、同点は最初の既存recordを保持する。

keyは次の条件をSHA-256へ入力する。

- 明示identity、機体・controllerのIDと原文SHA-256、catalog・aircraft・scenario・environment・physics・scoreのversion。
- seed、tick上限、Hz、有効なHUD表示条件、Assistance、Weather。
- 記録headerに封印された実ControlModeとShared authority、course。
- 初期datum位置・速度、quaternion、角速度、wind、尾翼取付角、pilot位置・速度、および記録された初期曲げ係数。

- finite f64は負zeroをpositive zeroへ正規化してbig-endian IEEE-754で符号化する。
- 画質、presentation、build来歴は比較条件と独立して保持する。
- 記録自身からkeyを再生成し、保存keyとの一致を検査する。

- HUD表示条件は主要telemetry、姿勢・方位、風、flight-path、迎角、基本数値群、角速度、尾翼・pilot補助数値群の有効性で比較する。Fullと同じ内容のCustomは同じ比較群となり、表示効果のないWarnings設定は中立値へ正規化する。
- 必須異常表示はWarnings設定と独立して表示する。保存したInformationと各cue設定はそのまま保持する。
- 任意`identity_metadata`は、未指定・既知v6・その他方式のrawを排他的に保持する。
- 現方式の記録だけを順位付けする。block欠落、旧v2〜v5を含むその他方式、構造情報不足の記録は未順位で一覧・Replayへ読み戻し、元key・原文を保持する。
- 既知v6は数値と保存keyの整合を検証して受理する。

- build来歴は4種のsource fingerprint、Cargo.lock SHA-256、観測したrustc・target・profileを保持する。
- 機体・環境・scenarioのsource fingerprintは共有実装と登録データから導出し、各adapterはその来歴を記録へ付与する。
- `BPG_NATIVE_SOURCE_SHA`が明示された場合だけsource commit宣言値を保存する。
- この宣言はlocal treeのclean状態を保証しない。
- 取得不能値は不明のまま保持する。
- 共有Result/Replayの技術情報は有界scalarを表示し、未知rawの方式表示はu32に限定する。

### 保存adapter

- WebのIndexedDBはversion 4を用い、record・metadata・PB更新を同一transactionで確定する。
- 旧DB version 1–3は内容を保持して明示的に拒否する。
- 旧DB移行、metadata backfill、互換index再構築を行わない。
- PB indexはRust由来の方式revisionを新規entryへ保存する。一覧に含まれるPB候補だけをRust selectorで再判定し、現行physics・方式で適格な記録へバッジを付ける。旧索引と記録原文を保持する。

- Title previewは最大3件である。
- PB探索は保存された全候補をcursorで処理し、preview件数へ制限しない。
- 失敗時はtransactionをrollbackしてselectorを解放する。
- Nativeも共有producer/selectorを利用し、filesystem上の全候補を検査する。
- 同点ではpath昇順の最初の記録を保持し、新しい索引用DBを設けない。

### 意味識別子の更新責務

| 変更対象 | 更新する識別子 |
| --- | --- |
| 運動方程式・積分・接触算法・数値結果へ影響する依存 | physics model |
| 質量・慣性・空力係数・機体の物理形状 | aircraft model |
| controllerの設定データ | controller IDと原文SHA-256 |
| 制御算法・PIDの数値規則 | physics model |
| 不変scenario・発進条件・接触proxy・会場条件 | scenarioと必要なcatalog/model |
| WindField・環境の意味と数値条件 | environmentと必要なscenario |
| 終了・飛距離・採点 | score definitionと必要なphysics |
| 比較入力・hash符号化・適格性 | Personal Best comparison |

- 実装者とreviewerが更新対象を確認する。
- テスト、証明注釈、同値な整理、描画依存だけの変更は来歴として識別する。
- 意味同値の自動判定、source hash allowlist、attestation表を作らない。
- 比較方式の導入だけを理由にphysics/scoreを更新しない。

## Replayとquery時刻

- Replayは保存snapshotの補間queryであり、物理を再積分しない。
- Pause、seek、再生速度は同じRustのclockへ作用し、graph cursorと3Dが同じrecord時刻を参照する。
- Resultへ戻る際は元の確定状態を表示し、cursor状態へ置換しない。

- 厳密な保存時刻はそのsample、区間内部は終点sampleが持つ尾翼角・入力・曲げ係数を用いる。確定終端時刻ではcanonicalなevent投影を使う。
- 尾翼荷重は厳密な保存時刻の値を使い、区間内部では直前の受理sampleの値を保持する。HUDはその記録値の合力norm（N）を表示し、FRD力とdatumまわりのモーメントはJSON/CSVへ出力する。
- 共有UIの分析cursorとReplay操作は、ownerが保有するrecordの有効な時刻範囲へ認可する。
- 結果・分析・再生poseは同じrecordを参照し、元のfinalization・terminal stamp・確定scoreと、cursor時刻の表示投影を区別する。

- 同じrecordのseek・clock・再生速度の変更はdatasetを保持する。
- recordの交換とarchive開閉は共有ownerが管理し、保存・読戻し通知は要求IDと元record sourceを照合して認可する。

- Attractはplayerの飛行と独立した有界record・clockを使う。
- demo recordをplayerの結果・保存・exportへ混入させず、Attractからのplayer exportは拒否する。
- seedはwire境界でlow/highの32bitへ分割し、整数精度を維持する。

- tick/fraction queryは整数tickと`[0, 1)`のfractionを受け取り、`(n, 1)`と`(n+1, 0)`を同一時刻として扱う。
- 保存sampleとfinalizationの整合は保存した組の厳密一致で検査する。
- 微小fractionを絶対tickへのf64加算で消失させず、隣接sampleの局所時間差から補間率を求める。

- 位置・速度・身体状態は線型補間、quaternionは最短経路slerp、角度はwrap-awareに補間する。
- actuator・入力・曲げ係数はexact sample時刻で保存値を返し、内点では終端側sampleの保持値を返す。HUDのパイロット目標位置も同じqueryから取得する。
- fractional terminalにも同じ規則を適用する。
- 範囲外queryは拒否し、physics・原recordを変更しない。

- 秒queryは有限な`0 <= seconds <= duration_seconds`を受理する。
- 終端秒と一致した場合は保存終端を優先し、tick/fractionを正規化する。
- 微小な正durationが秒では0へ丸められる場合もseconds=0で保存終端を返す。
- 内点は表示秒に変換した隣接sampleから選び、局所秒差の比で補間する。
- 同じ秒へ丸められたsampleを個別指定する場合はtick/fraction queryを使う。
- epsilonによる時刻移動やsample削除で整合を補わない。

数値・境界・容量・round-trip・adapterの検査は[検証](verification.md)、離散的な所有・保持の保証は[形式検証](formal-verification.md)に定める。
