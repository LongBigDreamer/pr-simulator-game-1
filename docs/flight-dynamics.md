# 飛行力学

- 本書は、共有Rust coreの座標系、6DoF、風場、空力、発進、着水判定を定義する。
- パイロットの移動質量と操縦保護は[飛行制御](flight-control.md)、外部データと保存形式は[データ形式](data-and-formats.md)、数値検証は[検証](verification.md)に従う。
- 公開機体は合成モデルである。
- 数値計算の正しさ、明示した入力列での飛行、実機の予測精度を分けて評価する。

## 座標系と単位

単位はSIとし、距離m、速度m/s、角度rad、角速度rad/s、質量kg、力N、モーメントN mを使用する。
内部数値は`f64`を基本とし、描画境界で必要な`f32`等へ変換する。

| 座標系 | x | y | z | 原点 |
|---|---|---|---|---|
| Navigation（NED） | 北 | 東 | 下 | 発進地点の水平位置と基準湖面の交点 |
| Body（FRD） | 前 | 右 | 下 | 機体構造の固定datum $O$ |
| 描画用world | 東 | 上 | 南 | NEDと同じ原点 |

- 彦根会場の水平原点はWGS84緯度35.294075°、経度136.254448°とし、局所NEDの $N=E=0$ に対応させる。
- 鉛直原点は描画用の平均水面とする。
- 合成重心高度 $h$ のNED下向き成分は $-h$ である。
- 発進台前縁は水面上約10 mにあり、台の幾何形状と機体の発進高度を個別に管理する。
- 楕円体高・標高・geoid補正・湖面基準・基準epochはオフライン処理で明記する。物理高度は局所NEDの湖面基準から求める。

- `Point`と`Vector`、`BodyFrame`と`NedFrame`を型で区別する。
- `Point − Point`は`Vector`、`Point + Vector`は`Point`であり、異なるframeの暗黙加算を禁止する。
- 機体構造の固定点はdatum $O$ からのoffsetで表す。
- パイロットの移動後も、形状の原点はdatumに保持する。

姿勢quaternionはHamilton積、scalar-first $(w,x,y,z)$、単位長、body-to-NEDの能動回転とする。
$q_{NB}$ と $R_{NB}$ はbodyのベクトルをNEDへ変換する。

```math
v^N=R_{NB}v^B,\qquad v^B=R_{NB}^{T}v^N
```

- 角速度 $(p,q,r)$ はbody表現の右手系であり、正rollは右翼下げ、正pitchは機首上げ、正yawは右旋回方向である。
- Euler角は表示時にquaternionから導出する。
- quaternion補間は $q$ と $-q$ の同一姿勢を考慮して最短経路を選ぶ。

描画座標への変換は次式とする。

```math
\begin{bmatrix}X\\Y\\Z\end{bmatrix}
=C\begin{bmatrix}N\\E\\D\end{bmatrix},\qquad
C=\begin{bmatrix}0&1&0\\0&0&-1\\-1&0&0\end{bmatrix}
```

- モデルのローカル軸も $C$ で変換済みなら、描画姿勢は $C R_{NB} C^T$ である。
- asset固有の前方軸が異なる場合は取り込み時の固定変換を記録する。
- Three.jsのquaternion引数順 $(x,y,z,w)$ への変換は描画adapterで行う。

## 状態と6DoF積分

- `FlightState`はdatumのNED位置・対地速度、body-to-NED quaternion、body角速度、パイロットの前後位置・相対速度を保持する。
- 合成重心の位置・速度・慣性は[移動質量の力学](flight-control.md#移動質量の力学)から導出する。
- body成分の対地速度は $R_{NB}^{T}v^N$ であり、対気速度と区別する。
- 質量・慣性・空力モデル・環境・操縦入力・積分刻みを明示的に渡す。

### 固定質量時の基準方程式

- 以下はパイロット相対位置が固定され、合成重心基準の状態へ変換した場合の基準式である。
- 移動中は[移動質量の運動量収支](flight-control.md#移動質量の力学)を使用する。
- 約500 m・数十秒のフライトを対象とし、地球回転と局所NEDの曲率を省略する。
- 空力合力と重心まわりのモーメントをbody成分で受け取る。

```math
\dot p^N=v^N,\qquad
\dot v^N=\frac{R_{NB}F^B}{m}+\begin{bmatrix}0\\0\\g\end{bmatrix}
```

```math
\dot\omega^B=I_B^{-1}\left(M^B-\omega^B\times(I_B\omega^B)\right),\qquad
\dot q_{NB}=\frac12 q_{NB}\otimes(0,\omega^B)
```

対称機の積慣性は次の符号で表す。外部形式では $I_{xz}$ が行列成分か積慣性かを明記する。

```math
I_B=\begin{bmatrix}I_{xx}&0&-I_{xz}\\0&I_{yy}&0\\-I_{xz}&0&I_{zz}\end{bmatrix}
```

### 機体と慣性の検証

- `AircraftModel`はパイロットを除く機体質量・CG位置・datumまわりの固定慣性、パイロット質量・固定高さ・移動限界と軸別尾翼actuator限界を保持する。
- 機体質量は正、パイロット質量は非負とし、全値の有限性を検証する。
- `InertiaTensor`は対称正定値性に加え、次の半正定値性を検査する。

```math
\Sigma=\tfrac12\operatorname{tr}(I)\operatorname{Id}-I
```

- 主慣性の三角不等式は等号を許容する。
- $\Sigma$ の全7主小行列式を非負、$I$ の先頭主小行列式を正とする。
- 根拠は[Wensing et al., Eq. 9・13](https://arxiv.org/pdf/1701.04395)である。

- 入力binary64を厳密な二進数として扱い、指定点まわりの慣性を検査する。
- $2\Sigma$ の各項をmantissaとexponentへ分解し、次数3以下の積の符号を固定長整数で求める。
- 各項は $2^{-3222}$ の整数倍であり、最大162積の絶対和は6305 bit未満となる。
- 100個の64 bit limbへ収容し、heap・追加依存・traceや積のoverflow/underflowを回避する。
- 厳密に表現された回転後の境界テンソルは受理し、外部計算で丸めた成分も最終binary64値で再検査する。
- 正定値性の失敗は`NonPositiveDefiniteTensor`、物理整合条件の失敗は`NonPhysicalInertiaTensor`とする。
- 機体CGを $r_a$ とすると、$I_{a,CG}=I_{a,O}-m_a(\lVert r_a\rVert^2\operatorname{Id}-r_ar_a^\mathsf T)$ も物理慣性として検査する。
- 連成質量行列・運動量・重力モーメントは一次質量モーメント $h=m_ar_a+m_pr_p$ を共有し、launch・telemetry・trimは合成CG $h/(m_a+m_p)$ を用いる。
- 機体生成時に検証し、移動質量の連成行列と各RK4 stageでは保存済みテンソルを使用する。

### RK4と原子的更新

- `advance`は正の有限timestep、有限の一定パイロット加速度、重力、機体モデル、現在状態、外力providerを受け取る。
- providerは空力などの非重力外力をbody-frame wrenchとして返す。
- coreが全質量への重力合力と、機体・パイロットの各CGに働く重力のdatumまわりモーメントを加える。
- 運動量収支の未知量はbody成分の $d v_O^B/dt$ と角加速度である。
- 積分状態のNED速度へ変換する際は次式を使い、座標成分の微分と物理加速度を区別する。

```math
\dot v_O^N=R_{NB}\left(\frac{d v_O^B}{dt}+\omega^B\times v_O^B\right)
```

- 全4 stageで位置・速度・姿勢・局所風・荷重を再評価し、中間状態と出力状態のquaternionを単位長へ射影する。
- 一定加速度を保持するパイロットの位置・速度は各stage時刻と出力時刻で解析解を与える。
- 連成力はstageごとに再評価する。
- stage間のパイロット位置の極値も検査し、移動限界を超える加速度を拒否する。
- 成功した出力状態を返し、stageの失敗は元の型付きエラーとして返す。
- 力学stepは固定サイズの値と借用データで計算する。

## 定常風場

- `WindField`はNED位置に対する空気のNED速度、すなわち空気の移動先を返す。
- 気象資料の「吹いてくる方向」は出典の定義を確認してオフラインで変換する。
- 上昇流の $W_D$ は負である。
- 1フライトの基本環境は時間不変とする。

```math
W=W(x,y,z),\qquad V_{air}=V_{ground}-W
```

- 公開APIはUniform、Analytic linear gradient、Gridの検証済みconstructorを提供する。
- queryは`velocity_at(Point3<NedFrame>) -> Result<Vector3<NedFrame>, WindError>`とし、位置から風速を求める。
- linear gradientは基準NED位置・風速と、行を速度成分、列を位置成分とする $3\times3$ 勾配で定義する。
- Gridは不変の速度sliceを借用する。
- 共有`HybridSessionPreparation`が同じ風場を使う機体・発進・controllerを準備する。

- Gridの原点、N/E/D各軸の正の間隔、各軸2以上の点数、NED速度列を検証する。
- 配列はNが最速、次いでE、Dとし、添字は`((d * count_e) + e) * count_n + n`である。
- 三線型補間を用い、各軸の閉区間`origin .. origin + spacing * (count - 1)`を受理する。
- 上端は有限かつ原点より大きい必要がある。
- overflowまたは丸めによる区間の退化は`WindError::InvalidGridDomain`とする。
- 上端の添字換算に伴う丸めを補正する一方、1 ULPでも領域外の位置は拒否する。
- 全機の評価点を含む領域の確保は呼出側の責務であり、外部形式も同じcore検証を使って原因を`EnvironmentFormatError::Wind`へ保持する。

- 風は局所対気速度、$V/\alpha/\beta$/動圧、係数、力・モーメント、6DoF、FBW観測へ一貫して作用する。
- 向かい風・追い風・横風・上昇流・wind shear・左右非対称流を、各評価点の対気速度から計算する。位置の積分には対地速度を使う。

```math
\frac{dW}{dt}=(V_{ground}\cdot\nabla)W,\qquad \frac{\partial W}{\partial t}=0
```

- 定常場でも移動中に経験する風は変化する。
- 回転流の応答は、離散要素間の相対風速と荷重差から求める。
- 一様定常風では同じ対気初期条件の姿勢・対気運動を比較し、対地速度を固定した発進の試験と区別する。
- 時間依存gustとstochastic turbulenceは未対応であり、追加時には明示的なsimulation timeと状態のAPIを定義する。
- 環境データのschema、出典・仮定、波・空との対応は[データ形式](data-and-formats.md)に従う。

## 全機静的空力表

`StaticPolar`は一つの解析方式・離散設定・参照量を持つ、全機の非線型な静的空力表である。
`StaticPolarRow`は迎角`alpha_rad`と、`StaticPolarCoefficients`の独立した7列を持つ。

| 列 | 係数 |
|---|---|
| `lift` | $C_L$ |
| `induced_drag` | $C_{Di}$ |
| `profile_drag` | $C_{Dv}$ |
| `side_force` | $C_Y$ |
| `roll_moment` | $C_l$ |
| `pitch_moment` | $C_m$ |
| `yaw_moment` | $C_n$ |

- 全機のprofile dragをこの表へ集約し、総抗力 $C_D=C_{Di}+C_{Dv}$ は計算値とする。
- 表の $C_{Di}$ は自由空間の値である。状態による評価は水面効果係数 $\phi$ を乗じた値を用い、評価結果の係数は乗算後の値を返す。`coefficients_at` は表の値をそのまま返す。
- 2行以上、全値有限、迎角の厳密単調増加、$C_{Di},C_{Dv}\ge0$、共通面積 $S$・span $b$・MAC $c$ の正値・有限性を構築時に検証する。
- 負の揚力・モーメントは有効である。
- 内部値を非公開とし、検証済みconstructorから構築する。
- 各列を区分線型補間し、節点では元の行、両端では閉区間の値を返す。
- 表外は固定の理想平板baselineへC1接続する。$C_L=\sin(2\alpha)$、$C_{Di}=0$、$C_{Dv}=d_{min}\cos^2\alpha+2\sin^2\alpha$、横力・moment係数は0とし、$d_{min}$は表内profile dragの最小値とする。
- 接続幅は各端から$\min(\pi/6,\text{周期端までの距離}/2)$とする。signed係数を端点の元片側勾配とbaselineの値・勾配によるcubic Hermiteで接続し、抗力は平方根を接続して二乗する。
- 零抗力端点の非零勾配、接続係数の非有限値・二乗上界違反を構築時に拒否する。校正表は$-\pi<a\le0\le b<\pi$を満たし、trim探索は元の表内に保持する。
- 全機baselineのmomentは既存基準点Pを合成の代表作用点とする。表外は飛行継続用の準定常近似であり、実機の失速・圧力中心移動・動的失速の同定には機体固有の高迎角データを要する。

- `StaticPolarMetadata`は解析方式、離散設定ID、非ゼロmodel versionを持つ。
- 設定IDは離散設定を識別し、解析方式・対象・参照量を揃えた一つの表を選択する。
- 行と設定IDを借用し、迎角に対して補間する。Re依存と設定間の補間を追加する場合は、表の軸と参照条件を定義する。

### 力とモーメント

全機静的荷重は各RK stageのdatum $O$ で風を評価する。

```math
v_O^B=R_{NB}^{T}(v_O^N-W_O^N),\qquad V=\lVert v_O^B\rVert,\qquad q_\infty=\frac12\rho V^2
```

```math
\alpha=\operatorname{atan2}(w,u),\qquad \beta=\operatorname{atan2}(v,\sqrt{u^2+w^2})
```

```math
e_V=(\cos\alpha\cos\beta,\sin\beta,\sin\alpha\cos\beta),\quad
e_L=(\sin\alpha,0,-\cos\alpha),\quad
e_Y=(-\cos\alpha\sin\beta,\cos\beta,-\sin\alpha\sin\beta)
```

```math
F_{static}^B=q_\infty S(-C_D e_V+C_Y e_Y+C_L e_L)
```

- $\beta=0$ の表を現在の $\beta$ の力基底で表すkinematic continuationは設計仮定であり、横滑りの非線型係数を同定したものとして扱わない。
- 実装は速度成分の比を使う同値式により、先に $1/V$ を求める微小速度のoverflowを避ける。

`moment_point_from_datum`はbody固定点 $P$ の $r_{OP}$ であり、移動する合成重心 $G$ と区別する。
`PolarMomentAxes`は`BodyFrd`または`WindAtBetaZero`を明示し、roll・yawは $b$、pitchは $c$ で次元化する。

```math
\widetilde M_P=q_\infty S(bC_l,cC_m,bC_n)
```

`WindAtBetaZero`は表の $\beta=0$ に対応する次の列ベクトルでbodyへ回転し、現在の $\beta$ では回転しない。

```math
e_x^0=(\cos\alpha,0,\sin\alpha),\quad e_y^0=(0,1,0),\quad
e_z^0=(-\sin\alpha,0,\cos\alpha),\qquad M_P^B=[e_x^0\ e_y^0\ e_z^0]\widetilde M_P
```

```math
M_{O,static}^B=M_P^B+r_{OP}^B\times F_{static}^B
```

- 評価順序は次元化、軸回転、datumへの移送とする。
- 上記のbody y軸回転は同じ $b$ を使うroll/yawだけを混合し、$\operatorname{diag}(b,c,b)$ と可換である。
- pitchとroll/yawを混合する一般回転では、$b\ne c$ の場合に順序が結果へ影響する。
- `BodyFrd`は次元化した値をそのままbody成分とする。
- 原点移送は一度だけ行い、XCP由来の追加モーメントを加えない。
- $P$ の点速度や風で表を再評価しない。
- 参照点を変える試験は、移送後のdatum荷重と移動質量系の応答を比較する。

- `StaticPolarLoad`は静的荷重だけを返す。
- `AerodynamicLoadProvider`はStaticPolarとHybridを排他的に選び、全機荷重を重複生成しない。
- 静的空力表単独では迎角未定義のゼロ流・純横方向流を`UndefinedFlowAngle`として拒否する。

## 水面効果（地面効果）

水面近傍では翼端渦と吹き下ろしが水面に抑制され、誘導抗力が減少する。本モデルはWieselsbergerの鏡像渦モデルによる低減係数を誘導抗力へ乗じる。

```math
\phi(h,b)=\frac{(16h/b)^2}{1+(16h/b)^2},\qquad C_{Di,\mathrm{eff}}=\phi\, C_{Di}
```

- 出典: Wieselsberger (1921, NACA TM 77)。Anderson『Introduction to Flight』の概算式と同一である。
- 全機表: $h$ は主翼の代表点の水面上の高さ、$b$ は表の参照spanとする。代表点は主翼のquarter-chord線の投影面積加重重心であり、幾何が一度だけ導出する。両荷重経路は代表点と状態から係数を導出する単一の導出を用いる。幾何を持たない表単独の評価はdatum $O$ で評価する。
- 尾翼: $h$ は各proxy点の水面上の高さ、$b$ は面のprojected spanとする。実荷重とreference荷重へ同じ係数を適用する。
- 水面は静水面 $D=0$ の平面とする。波高は考慮しない。
- 高さが負の場合は水面へclampし、$\phi=0$ とする。水面への接触で飛行は終了するため、定常な飛行状態では現れない。
- 適用範囲は誘導抗力のみとする。揚力勾配・ピッチングモーメント・尾翼への吹き下ろしの高度依存は導入しない。全機表は高度の軸を持たず、$C_L$・$C_m$ の高度依存は表のデータから導出できないためである。
- 主翼proxyの差分は誘導効果を再適用しない既存方針を維持し、係数を適用しない。
- 定常滑空の解とtrim探索は係数を条件として受け取る。釣り合いの残差とwrenchの双方が条件の係数を誘導抗力へ適用する。呼出側は飛行評価と同じ導出で得た係数を渡し、自由空間の作動点は `FREE_AIR` を明示して渡す。機体文書のtrim節は高さを指定しないため、その作動点は自由空間である。
- 物理モデルの変更に伴い `PHYSICS_MODEL_VERSION` を11へ更新した。personal bestの適格は現行versionとの完全一致を要するため、version 10以前の記録は適格とならない。

## 現在の流れを基準とするハイブリッド空力

- `HybridModel`は全機静的空力表と、重複しない主翼・水平尾翼・垂直尾翼の`HybridSurface`を借用する。
- 独立した面の評価用fixtureは一部の面だけを持てるが、欠けた尾翼への非ゼロincidenceは`UnsupportedControl`となる。
- `HybridAerodynamicLoad`は正の密度と一つの定常風場を保持し、構築・評価にheapとI/Oを要しない。

### 面形状と局所frame

- `HybridSection`はbody FRDのquarter-chord点と非負chordを持ち、zero-chord tipを許容する。
- 全区間の面積は正とする。
- 投影span座標は主翼・水平尾翼でbody y、垂直尾翼でbody zとし、厳密昇順である。
- 隣接sectionのchordとquarter-chord点を線型補間する。
- 投影幅 $\Delta u$ とy-z面内の実幅 $\Delta s$ を区別し、sweepのx成分は作用点へ反映する。
- span面積には加えない。
- 実面積は片面のplanform面積とする。

```math
S_{projected}=\sum_j\Delta u_j\frac{c_j+c_{j+1}}2,\qquad
S_{surface}=\sum_j\Delta s_j\frac{c_j+c_{j+1}}2
```

```math
\int_j c(u)^2du=\frac{\Delta u_j}3(c_j^2+c_jc_{j+1}+c_{j+1}^2),\qquad
MAC_{projected}=\frac{\int c(u)^2du}{S_{projected}},\qquad AR_s=\frac{b_s^2}{S_{projected,s}}
```

```math
\bar r=\frac{1}{S_{projected}}\sum_j\Delta u_j\frac{c_j+c_{j+1}}2\cdot\frac{r_j+r_{j+1}}2
```

- $\bar r$ はquarter-chord線の投影面積加重重心であり、面の代表点である。水面効果など面を1点の高さで評価する効果は代表点を用いる。

- surface MACは同じ積分の $\Delta u$ を $\Delta s$ へ置き換える。
- slopeには面全体の投影ARを使い、strip幅のARを使わない。
- 主翼がある場合は全機表の $S,b,c$ を主翼の投影面積・全幅・MACと照合する。
- `HybridProxy`は一つの直線section区間を覆い、正の実面積weightと面積重心のquarter-chord作用点 $r_i^B$ を持つ。
- 区間の隙間・重複・異なるgeometryへの流用を拒否し、weight和と面積を照合する。
- `MirrorSpan`はsection・proxy・anchor・frameの反射対称性を要求する。
- 幾何照合の相対許容差は $10^{-10}$、flowは通常流域からplate荷重へ連続に接続する。

- local-to-bodyの正規直交frame $Q_i$ はlocal spanをsectionのy-z方向へ整合させ、twistとdihedralを含む。
- 固定normalは $n_i^B=Q_i(0,0,1)$ とし、投影spanへdihedralのcosを重ねて乗じない。
- `HybridAnchor`は有限の $C_{L,anchor,i}$ と幾何迎角 $\alpha_{anchor,geom,i}$ を持つ。
- anchorと有限翼slopeに含まれる誘導効果へXFLRのAiを再適用しない。
- proxy作用点と全機の固定モーメント参照点は独立である。

### 局所流と荷重差分

- 各RK stageの現在のdatum $V,\alpha$ からreferenceを作り、referenceのbeta・rate・局所風差・尾翼角を0とする。
- 固定の元解析迎角・速度へ戻さない。
- body y成分が厳密に0なら $v_{ref}^B=v_O^B$ を直接使い、再構成誤差や微小残差のclampを追加しない。

```math
v_{ref}^B=V(\cos\alpha,0,\sin\alpha),\qquad
p_i^N=p_O^N+R_{NB}r_i^B,\qquad
v_i^B=v_O^B+\omega^B\times r_i^B-R_{NB}^{T}(W_i^N-W_O^N)
```

- datumと全proxyの位置で同じ風場を評価する。
- 固定翼の点速度へパイロットの機体内相対速度を加えない。
- actual/referenceのlocal速度は $Q_i^Tv_i^B$ と $Q_i^Tv_{ref}^B$ であり、forward/downから幾何迎角を求める。
- 理想有限翼の小擾乱slopeを次式とし、小さい正ARでも正のslopeを保つ同値式で評価する。

```math
a_s=\frac{2\pi}{1+2/AR_s},\qquad
C_{L,i}=C_{L,anchor,i}+a_s(\alpha_{geom,i}-\alpha_{anchor,geom,i}+\delta_i),\qquad
q_i=\frac12\rho\lVert v_i^B\rVert^2,\qquad q_{ref}=\frac12\rho V^2
```

- `TailIncidence`は水平・垂直尾翼のphysical effective incidence $\delta_e,\delta_r$ を持ち、主翼の $\delta_i$ は0とする。
- 操縦intentやbody正方向の指令と符号を区別する。
- 後方水平尾翼の正 $\delta_e$ は負pitch momentを生む。
- 垂直尾翼のlocal spanをbody +z、normalをbody -yとするframeでは、正 $\delta_r$ は正body側力・負yaw momentを生む。
- 同じframeで正betaは負側力・正yawの復元moment、正yaw rateは負yawの減衰momentを生む。

```math
\Delta F_{wing,i}^B=-S_i\{q_i C_{L,i}(actual,0)-q_{ref}C_{L,i}(reference,0)\}n_i^B
```

```math
L_i=q_i S_{projected,i} C_{L,i},\qquad
D_i=q_i S_{projected,i}\left(C_{D0}+\phi_i\frac{C_{L,i}^2}{\pi AR_s e}\right)
```

- 主翼の差分は固定normalに沿う。尾翼は局所流に直交する揚力、流れと逆向きの抗力、quarter-chordの固有モーメントから実荷重とreference荷重を求める。
- 全機静的荷重へ主翼の差分と尾翼の実荷重・reference荷重の差を一度加える。面別の実荷重は全機polarの内訳ではなく合成モデルの値を表す。
- 尾翼stripの誘導抗力には面全体のARを使う局所二乗近似を使用する。非一様流でのstrip間相互誘導は近似の範囲外である。水面効果係数 $\phi_i$ はproxy点の水面上の高さと面のprojected spanから求める。
- 抗力内訳: 評価ごとに、全抗力をdatum対気速度と逆向きの成分として定義し、誘導抗力と形状抗力へ分解する。誘導抗力は静的表の誘導抗力列へ継続gate $k$ を掛けた値と、尾翼stripの局所誘導抗力のactual/reference差へ同じgate重みを掛けた値の和である。いずれの誘導抗力も水面効果係数を適用した後の値である。形状抗力は全抗力から誘導抗力を引いた残差であり、静的表の形状抗力列、尾翼の零揚力抗力増分、側力と増分のdatum流方向への射影差を含む。plate域では誘導抗力を0とする。対気速度0では両成分とも0とする。
- 両尾翼の $e=0.7$、$C_m=0$、水平 $C_{D0}=0.0038517428696657075$、垂直 $C_{D0}=0.003907975667072787$ は固定の合成値である。$C_{D0}$ は速度9.7 m/s、動粘性係数 $1.5\times10^{-5}$ m²/sの両面全層流平板として[NASAの式](https://ntrs.nasa.gov/api/citations/20100031107/downloads/20100031107.pdf)から求める。
- 翼の線型揚力近似はanchorから約±0.2 radを物理的な目安とする。この通常域から下記のplate荷重へ連続に移る。

### 通常流域と全域継続

- 通常局所式の重み$g$はC1 smoothstepの積とする。角度差・control込み角度差・局所span角は絶対値0.2から0.4 rad、速度比は[0.8,1.2]から[0.6,1.4]、局所迎角は$\pi/3$から$5\pi/12$で1から0へ移る。
- 各proxyの増分は$g(W_{linear,actual}-W_{linear,reference})+(1-g)(W_{plate,actual}-W_{plate,reference})$とする。$g=0$では旧式を評価せず、$g>0$では全ての旧分母が正となる。
- plate圧力は局所速度$[u,v,w]$に対して$F_n=-\rho A\operatorname{hypot}(u,w)w$とし、尾翼の既存$C_{D0}$を等方抗力へ使う。incidenceは流速と法線を同じ回転で変換する。
- plateの作用点は既存quarter-chordから作動後chord方向へ$-0.25c$移した中弦点とする。局所offsetは$[-c\cos\delta/4,0,c\sin\delta/4]$で、momentはこの点の$r\times F$でdatumへ一回転送する。中立一様流ではactual/reference両差分が0となる。
- global betaも絶対値0.2から0.4 radでpolarから全機plateへ接続する。同じ重み$k$でreferenceを旧$V[\cos\alpha,0,\sin\alpha]$から$[u,0,w]$へ接続し、pure-spanでreference=0とする。全機plateには$d_{min}$の等方抗力を使う。
- 超過の記録: 成功した評価は、継続へ入る際に超過した閉じた包絡条件の集合を結果の`HybridLimits`へ保持する。対象は静的表の迎角域、大域beta、局所速度比、局所迎角差、control込み迎角差、局所span角、局所前進流、reference未定義であり、検出閾値は継続gateの内側閾値と同一とする。tick reportは公開状態で再評価した集合を保持する。集合は力・モーメントの計算へ影響しない。局所迎角そのもののgate（$\pi/3$から$5\pi/12$）に対応する包絡条件は存在しない。尾翼舵角の限界は評価結果へ記録せず、`TailIncidence`の構成エラーを維持する。
- 超過の表示: 共有appは準備済み荷重モデルで最新tickの公開状態を再評価し、tick reportと同一の超過集合を導出する。runtimeはこの集合を表示contextへ渡し、presentationは飛行中（実行・一時停止）に限り、集合が非空の間は検証域外である旨と超過した条件の要約をHUDへ警告として表示する。集合が空の間は何も表示しない。表示はScreenとVRで共有するHUD機構を使い、画面中央の視界を塞がない読出railへ置く。
- datum速度0でも各proxyの局所風・回転流を評価する。plate式は零速度・逆流・pure-spanで定義される。密度・モデル・観測値と、運動中の動圧・荷重・momentの有限性を検査する。

- `AerodynamicEvaluationError::Hybrid`は元の`AeroError`、`HybridSite`、`HybridLimit`を保持する。
- siteはDatum・StaticPolar・Surface・surface内Proxy index・TailIncidence・Aggregateを区別する。
- RK4境界は`AerodynamicStage`のFirst〜Fourthを付与し、元の原因を保持する。
- 非有限計算、風の失敗、unsupported controlは、それぞれ固有の型付きエラーとして保持する。
- 全stageと公開終端の検査に失敗したtickはcommitせず、直前のactuator・パイロット・tickを含む状態を保持する。

## 公開Playableモデル

- 公開既定は`bpg042-playable-hybrid-rewrite`のmodel 9、catalog 10 / scenario 11、`bpg040-tail-rate-feedback`のcontroller 4である。
- `assets/aircraft/playable-glider-v7.json`が質量・慣性・section・strip・anchor・全機polar・構造材寸法・視点mountを定義する。contentの`AircraftDefinition`が検証済みdocumentと借用viewのstorageを所有する。
- 公開既定の諸元は、TORICA 26代目REWRITEの公開設計データ（torica-org/torica-sim2026-unityの`src/AircraftData`）を解析的に換算した。質量・平面形・尾翼寸法・巡航点・安定微係数は同データの公表値を用い、全機polarは微係数集合から構成した。polarの`method`は列挙のうち最も近い`lifting_line`とし、表自体は揚力線計算の新規実行ではない。
- 機体慣性はdatumまわりでdiag(993.02176, 50.7894, 1028.25364) kg·m²とする。REWRITEの公表慣性テンソル$(I_{xx}, I_{yy}, I_{zz}) = (993.02176, 50.7894, 1028.25364)$ kg·m²をそのまま用いる。公表値の主軸回転$-5.102°$は対角近似として省略し、暗に含まれる積慣性は約3.1 kg·m²（対角成分の約0.3%）である。質量は機体47 kg（REWRITEの空虚質量）、パイロット57 kg（総質量104 kgとの差）とする。パイロットは中立位置でdatum上の点質量として合成するため、この位置では機体値が全機値と一致する。
- 内蔵コントローラはcontroller 4のgainを用いる。角速度から舵角への定常的な換算関係と、慣性で変わる角加速度・過渡応答を区別する。gainを慣性比だけで縮小する換算は採用せず、操縦支援を含む実tick経路の試験で挙動を確認する。
- 定常滑空は汎用の`SteadyGlideTrim`が、質量モデル・全機polar・`SteadyGlideConditions`から求める。指定した迎角区間で力の釣合を解き、合成重心まわりのモーメントを満たすパイロット位置を求める。
- 発進CGの水平投影は台前縁中央とし、既trim姿勢・実対気速度の曲げ・中立舵角による全接触外形を台の支持平面より上へ置く高さを共有appで導出する。登録形状では有限台に対する保守的な高さの余裕は14.74 mm以下。初速は確定位置の風をtrim対気速度へ一度加算する。
- 現行catalog・scenario・controllerの組合せを登録する。保存snapshotは記録時のデータから閲覧する。

| 面 | 投影面積 / span / MAC [SI] | strip | body quarter-chordとframe |
|---|---|---|---|
| 主翼 | 約18.891 / 24.907 / 0.816 | 全sectionとstrip境界で分割 | 33断面のテーパー翼・二段折れ上反角 |
| 水平尾翼 | 1.8126 / 3.36 / 0.53946 | 8 | $(-2.9,y,0.1)$、body frame |
| 垂直尾翼 | 0.67217 / 1.35 / 0.49790 | 4 | $(-3.5,0,z)$、$z\in[-1.275,0.075]$、$R_x(\pi/2)$ |

- 作用点は各区間の面積重心とし、線型に変化する翼弦・sweep・上反角から求める。
- 投影面積、実面積、MAC、局所frameを同じsectionから導出する。
- body alpha=0・正の前進流を各frameへ変換した幾何alphaをanchorへ保持する。
- anchor CLは主翼0.79638、水平尾翼-0.12406、垂直尾翼0とし、面全体の $AR=b^2/S$ から有限翼slopeを求める。主翼と水平尾翼のanchorは、巡航点の揚力分解とモーメント釣合から求めた各面単独の$C_L$である。
- 全機参照の $S,b,c$ は主翼の投影面積・span・MACから導出し、参照点は $P=O$、moment軸は`WindAtBetaZero`とする。

- 機体40 kg、パイロット60 kg、datum慣性 $\operatorname{diag}(900,1000,980)$ kg m²を合成入力とする。
- パイロットの $y=z=0$、前後範囲±0.4 m、最大速度0.3 m/s、最大加速度0.8 m/s²を使用する。

- datum alphaの校正表は[-0.20,+0.35] rad、約-11.46°〜+20.05°を覆う。失速点は$C_{LMAX}=1.7$へ達する$\alpha=0.14922$ radに置き、失速後は緩やかな$C_L$低下を仮定として置く。
- finの参照span角・各proxyの局所流・control込み迎角差は、通常式からplate荷重へC1接続する。機械的な尾翼角・slewの限界は機体JSONのactuator契約を適用する。

- 全機の11節点・7係数列をJSONに保持し、迎角順序、有限値、抗力等の物理境界を検証する。
- 実行時は保存された全機係数のPWL補間と局所荷重差を評価する。表外は固定baselineへ連続に接続する。

- trimは生成済みPWL列に対して求める。
- $V=10.6$ m/s、$\rho=1.15$ kg/m³、$g=9.80665$ m/s²、alpha探索区間[-0.02,0.10] radを使用する。密度は琵琶湖（標高約85 m）・7月の条件として、85 mのISA気圧と30 °Cから求めた約1.153 kg/m³を丸めた値である。
- datum荷重と合成重心まわりモーメントの釣合いからパイロット位置を計算する。
- 中立・`Hold`の初期目標はtrim位置とし、身体mappingの両端は±0.4 mである。
- controllerのsoft迎角保護は[飛行制御](flight-control.md#迎角と身体目標のsoft保護)に従う。

- 実データ導入時には来歴・座標・参照量・版・単位を再確認する。
- [XFLR5著者のmoment軸説明](https://sourceforge.net/p/xflr5/discussion/679398/thread/9fc00666c9/)と[解析上の制限](https://flow5.tech/xflr5/docs/Part%20IV:%20Limitations.pdf)を参照し、個別表の解析条件と`WindAtBetaZero`の対応を明示する。
- LLT/VLM、粘性・剥離・抗力評価の制約と、PWL補間・kinematic continuationという実装上の設計判断を区別する。

## 固定tickと発進

```math
\Delta t=0.01\ \mathrm{s},\qquad f_{physics}=100\ \mathrm{Hz}
```

- 固定tickの周期はcoreの公開定義を参照する。
- 成功時だけ整数tickと全physical stateを更新する。
- 描画は前後の有効snapshotを補間する。物理tickは共有coreの固定周期に従う。
- 遅延時もtickを飛ばさず、frame当たりの処理量を制限する。
- 回復不能な遅延と非表示状態では明示的に停止し、復帰後は保持した物理時刻から再開する。
- 入力を整数tickへ割り当てて保存する。
- 再現条件は、同じ初期条件と整数tickに割り当てた入力列である。

- 発進条件はdatumの対地位置・速度、姿勢、身体初期位置・速度を明示する。
- 合成重心の位置・対地速度を指定する形式は、`flight_state_from_composite_cg_launch`が身体状態・姿勢・角速度からmass-ratio offsetを使ってdatumへ変換する。
- trimからの生成では対気条件を明示し、CG地点の風を一度加算して対地速度を得る。
- 会場の位置・方位は共有の`assets/biwa-launch-venue.json`に従い、北から時計回り315°をheadingとcourse axisへ使用する。
- NEDの風を機体方位とともに回転せず、yawとtrim pitchを合成する。

- WeatherはCalm / Mild / Typical / Challenging / NearLimitを分類とし、具体的なscenario ID/versionと区別する。
- 登録環境は順に1/2/6/4/5であり、Typicalは共有のオフラインGrid環境6、その他は登録済みUniform環境を使用する。
- 0–5 m/sはゲーム設計上の主要範囲であり、公式運用限界として扱わない。
- 地上観測から湖上の3D場を一意に復元する仮定は置かず、観測・補間・仮定・適用範囲・seedを記録する。
- 環境のproviderは荷重・CG telemetry・位置queryで共用し、欠損した風を無風へ置換しない。

## 静水面への接触と採点

静水面はNEDの $D=0$ とし、登録した接触点のいずれかが $D\ge0$ へ到達した最初の時刻を使用する。
接触外形は共有`f64`構造形状から作る有限polytopeであり、次の中立頂点と可動群を準備時に構築し、採用した曲げ係数・尾翼角から各区間のbody座標へ投影する。

- cockpitは10断面の24角輪郭を使用する。
- 主翼と尾翼はJSONの全sectionで閉翼型輪郭を使用する。全chordを共通のcosine分布32区間で分割する。
- 桁はJSONの両端と半径から3D軸・直交frameを導出し、各端面を24角の輪郭として登録する。

- 各部分の凸包の全候補頂点を、物理用の共有`f64`構造形状から導出する。
- cockpit frameは同じshell内へ収める。
- 登録contactは固定順の構造頂点を使い、cockpitのframeとrimは半径を含めて外皮へ内包させる。
- 主翼の曲げ変形はcontentの共通producerが所有する。JSONの全質量・重力・EI・左右の半spanから等分布荷重の片持ち梁解を求め、基準対気速度に対する二乗荷重倍率を0.3〜1.6へ制限する。機体準備時に最大倍率の両翼端変位の有限性を検証し、表示mesh・桁・ribへ同じFRD変位を投影する。
- coreの`WingBendingFactor`は有限な符号付きの基準変位倍率と、閉区間内の線型補間を提供する。速度からの導出則と運用範囲はcontentが所有する。
- `AircraftDefinition::write_deformed_contact_points_with_factor`は準備済みの点順と可動群を保持し、明示係数と物理尾翼角からcaller所有のsliceへFRD点群を書く。速度入口は係数を一度導出して同じ処理へ委譲する。
- 水平尾翼はbody +Y、垂直尾翼はbody +Zを回転軸とし、両端の四分の一翼弦点の中央を回転中心とする。共有表示も同じ中心を使う。
- 同じ群の連続同一点を準備時に整理し、異なる可動群の境界点は別々に保持する。呼出側は成功した点群を採用し、演算失敗時の出力を再利用buffer内へ留める。
- 主翼表示は同値係数でframeを再利用する。明示係数からmesh・桁・ribを更新し、全bufferの更新成功後に係数を確定する。演算失敗後は次の更新で全bufferを再構築する。

- polytope内の点と回転後の鉛直座標は頂点の凸結合である。
- したがって全姿勢の静水面に対する支持量は全頂点の最大値と一致する。
- この有限形状に対する頂点省略誤差は0であり、`f64`の丸めと連続翼型・表示たわみの形状近似を別に扱う。
- 有限姿勢gridの表示頂点比較を、連続外形の全姿勢誤差上限として扱わない。
- 形状・荷重・trimの変更をaircraft modelとcatalog/scenarioの意味versionへ反映し、保存済みのidentityとJSON原文を保持する。

- 登録機体の接触点はdatum基準の固定順structural point群とする。区間開始の合成重心対気速度から準静的主翼係数を求め、尾翼の候補incidenceとともに点群を投影する。
- 主翼係数は100 Hz区間内で零次保持する。準備時にも同じ実対気速度から初期係数を求め、通常飛行とAttractはcaller所有の準備済みbufferを使用する。
- 隣接する成功tick間の状態を補間し、各点の到達fractionから最早eventを選ぶ。
- 位置・速度・角速度・身体状態は線型補間し、姿勢は短経路slerp、近角は既存nlerpを使う。
- 通常slerpでは線型項とsin/cosからdown座標の内部極値を隔離する。
- nlerpでは正の二次分母を払った三次式の導関数から区間を隔離する。
- 固定節点に一致しない接線と短い侵入・離脱も調べる。線型移動する対応点を含む隔離と丸めの契約は[検証仕様](verification.md#回転接触の隔離と丸め)に従う。
- 最初の到達区間を同じ補間状態上で二分探索して確定する。
- 後続RK stageまたは公開endpointが風格子の外へ出る場合は、同じ開始状態・保持入力から最大48回のhorizon二分で有効な短縮RK4区間と接触を探索する。有効な各区間の最早補間接触を調べ、接触が得られたhorizonをさらに縮めて終端時刻を精密化する。
- 部分区間で全RK stageと接触状態の実荷重検査が成功した終端だけを採用し、fractionを元の10 msへ換算する。接触未発見時は元のsite・cause・stageを返し、接触solverの演算失敗はその原因を返す。
- horizonに対するRK stageの有効性は非線型であり、この有界探索の保証範囲は実際に評価した有効区間とその接触補間である。

- 終端の位置・姿勢・actuator・身体状態は同一時刻へ揃える。
- 区間開始時の既存形状を最初に調べ、接触済みなら直前snapshotの状態・incidence・pilot target・係数で終了する。入力採用直後の同時刻接触では更新後の値を終端境界eventへ保存し、正のfractionでは全RK4 stageへ保持した更新incidenceを使う。
- 内部接触検出はbody stateを補間し、tail tickが同時刻のphysical incidenceとpilot targetを付ける。
- `advance_tail_flight_tick_with_contact`はfractional terminal sampleだけを返し、接触後のinteger-tick stateを公開・保存しない。
- Result・graph・Replayは同じ終端sampleを参照する。

- `TailFlightScenario::run`は100 Hzの機器非依存入力列を順に適用し、最初のWaterContactまたはTimeLimitで終了する。ここでいうTimeLimitは入力列の終端であり、sessionの飛行自体にtick上限はない。飛行はWaterContact、操縦者による終了、シミュレーション失敗でのみ終了する。
- Distance score v1は、発進course axisに対するdatumの符号付き水平変位projectionである。
- 右向きcross-track変位と直線水平変位長を独立metricとし、軌跡長・CG移動・公式競技計測と区別する。
- WaterContactではfractional terminal sample、TimeLimitでは最後の有効状態から採点して飛行を確定する。
- 接触面は静止した基準湖面、接触外形は採用した変形・尾翼角を反映した有限点群とする。

## 検証範囲

- 不正値、非正定値慣性、風場の適用範囲外、非有限計算は型付きエラーとして返す。
- 失速域を使用する場合は、その範囲を含む係数モデルを別途検証する。
- native/WASM比較はscenario・tick入力列・許容差を事前に固定し、失敗結果へ許容差を事後適合させない。

- CLIの`probe_hybrid_playability` exampleはTypical環境・既定seed・独自の4000tick観測窓を使用し、窓の終端で飛行中の列を中断して確定する。app回帰は自然終端まで飛行する。
- 通常列はNeutral、小pitch±0.05保持、100..109tickのfull nose-up pulse、pilot normalized±0.1への10tick移動とする。
- Manual・Shared（authority 0.5）・Automaticの18列でWaterContactによる自然終端を検査する。
- 追加列はfull pitch±1保持、pilot±1への100tick移動、1秒full nose-up pulseとする。
- pilot移動後の`Hold`と、200tick以降も毎tick`Set(±1)`する列を区別し、合計39列でtyped failure、datum/CG alpha、q、速度、incidence、実身体位置、effective targetを観測する。
- 連続`Set`は保護解除後の元target再適用、振動、早期適用範囲超過を検査する。

- 全成功tickは全RK4 stageと公開endpointの荷重検査を通す。
- 保存sampleのactual local load再評価、要求report、両pitch符号、独立yaw、slew、guard無効時の一致、未定義alpha、First stageの風エラー、`Hold`/`Set`、未登録identityを回帰検査する。
- 独立polar/trim/oracleと離散線型化は、明示入力列の受入と区別する。
- 検査結果は、明記したソフトウェア条件と数値予算に対して評価する。
