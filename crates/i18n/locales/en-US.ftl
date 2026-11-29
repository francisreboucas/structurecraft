# en-US — reference locale. Every key here must exist in all other locales (see test `parity`).
# Syntax: simple Fluent subset — key = text with { $arg }.

## Consistency issues
issue.none = No consistency issues.
issue.zero_length = Element { $element } has zero length.
issue.missing_level = Element { $element } references a level that does not exist.
issue.bad_area = Element { $element } has an invalid outline or thickness.
issue.dangling_ref = { $element } references missing entity { $target }.
issue.duplicate_name = The mark { $name } is used by more than one element.
issue.duplicate_grid = The grid name { $name } is used by more than one grid line.
issue.nodal_load_off_node = Nodal load { $load } is not at a joint (member end) and is ignored by the analysis.
issue.unknown_case = Load case { $case } does not exist.

## Design checks
check.bending = Bending
check.shear = Shear
check.deflection = Deflection
check.compression = Compression (flexural buckling)
check.bending_ductility = Bending (ductility x/d ≤ 0.45)
check.reinforcement = Required vs provided As
check.shear_strut = Shear (compression strut VRd2)
check.axial = Centered compression

## Assumptions (shown to the user — never hide simplifications)
note.braced_compact = Compact section, laterally braced (LTB not checked).
note.web_compact = Compact web (Cv = 1).
note.q_equal_one = No local buckling (Q = 1.0).
note.k_equal_one = Effective length factor K = 1.0.
note.single_reinforcement = Singly reinforced section.
note.as_required_reported = Reinforcement not defined: required As is reported.
note.elastic_uncracked = Elastic, uncracked deflection (no creep) — preliminary.
note.no_slenderness = Minimum eccentricity and second-order effects not considered.
note.no_second_order = Second-order (slenderness) effects not considered.
note.as_min_assumed = Minimum longitudinal reinforcement (0.4% Ac) assumed.

## Status
status.pass = OK
status.fail = FAIL
status.na = N/A

## Reports
report.element = Element
report.check = Check
report.demand = Demand
report.capacity = Capacity
report.utilization = Ratio
report.status = Status
report.clause = Clause
report.solver = Solver
report.assumptions = Assumptions:
report.summary = { $total } checks, { $fail } failing.

## Commands (command palette)
cmd.add_nodal_load = Nodal load
cmd.create_load_case = Create load case
cmd.delete_load = Delete load
cmd.set_rotation = Rotate member section
cmd.set_releases = Set member end releases
cmd.set_axis = Move member end points
cmd.create_grid_line = Create grid line
cmd.delete_grid_line = Delete grid line
cmd.create_level = Create level
cmd.create_member = Create member (beam/column/brace)
cmd.set_section = Change section
cmd.rename = Rename / set mark
cmd.delete_element = Delete element
cmd.add_member_load = Add distributed load
cmd.set_extension = Set domain data (rebar, …)
cmd.analyze = Run analysis
cmd.check = Run design checks
cmd.validate = Validate model
cmd.undo = Undo
cmd.redo = Redo

## Graphical interface (structurecraft)
ui.menu.file = File
ui.menu.edit = Edit
ui.menu.model = Model
ui.menu.analysis = Analysis
ui.menu.view = View
ui.menu.settings = Settings
ui.menu.help = Help
ui.menu.recent = Recent
ui.recent.none = No recent projects
ui.action.new = New project…
ui.action.open = Open…
ui.action.example = Open example (mixed frame)
ui.action.save_as = Save as…
ui.action.close = Close project
ui.action.quit = Quit
ui.action.undo = Undo
ui.action.redo = Redo
ui.action.delete = Delete element
ui.action.palette = Commands
ui.action.level = New level…
ui.action.beam = Place beam…
ui.action.column = Place column…
ui.action.brace = Place brace…
ui.action.load = Distributed load…
ui.action.analyze = Analysis results
ui.action.check = Check (NBR 8800 / NBR 6118)
ui.action.validate = Consistency issues
ui.tool.level = + Level
ui.tool.beam = ━ Beam
ui.tool.column = ▮ Column
ui.tool.load = ↓ Load
ui.view.iso = Isometric
ui.view.front = Front
ui.view.side = Side
ui.view.top = Top
ui.view.fit = Zoom to fit
ui.view.grid = Grid and levels
ui.view.loads = Loads
ui.view.labels = Marks
ui.view.color_material = Material
ui.view.color_ratio = Utilization
ui.settings.language = Language
ui.settings.units = Units
ui.help.navigation = Right button: orbit · Middle button or Shift+right: pan · Wheel: zoom · Click: select · Double-click or F: fit · Ctrl+K: commands
ui.help.navigation_short = Right: orbit · Middle: pan · Wheel: zoom · F: fit · Ctrl+K: commands
ui.help.agents = AI agents propose changes over MCP; they show up in the Proposals tab for you to review:
ui.help.repo = Source code on GitHub
ui.welcome.tagline = Modeling, analysis and design of steel and concrete structures
ui.welcome.drop = You can also drop a .stcad file onto this window.
ui.file.filter = StructureCraft project
ui.new.title = New project
ui.new.submit = Choose location and create…
ui.new.default_name = New project
ui.example.name = Mixed frame (example)
ui.example.intent = Load mixed frame example
ui.tree.filter = Filter by mark or section…
ui.tree.no_level = No level
ui.kind.beam = Beam
ui.kind.column = Column
ui.kind.brace = Brace
ui.kind.slab = Slabs
ui.kind.footing = Footings
ui.kind.plate = Plates
ui.kind.connection = Connection
ui.kind.member = Member
ui.kind.other = Element
ui.props.project = Project
ui.props.name = Name
ui.props.file = File
ui.props.revision = Revision
ui.props.load_cases = Load cases
ui.props.codes = Design codes
ui.props.hint = Select an element in the viewport or the tree to view and edit its properties.
ui.props.mark = Mark
ui.props.material = Material
ui.props.section = Section
ui.props.level = Level
ui.props.length = Length
ui.props.start = Start
ui.props.end = End
ui.props.reinforcement = Reinforcement
ui.props.bottom = Bottom
ui.props.top = Top
ui.props.stirrups = Stirrups
ui.props.longitudinal = Longitudinal bars
ui.props.ties = Ties
ui.props.cover = cover
ui.props.loads = Loads
ui.props.no_loads = No applied loads (self-weight goes into case G).
ui.props.checks = Checks
ui.apply = Apply
ui.add = Add
ui.tab.checks = Checks
ui.tab.analysis = Analysis
ui.tab.issues = Issues
ui.tab.history = History
ui.tab.proposals = Proposals
ui.checks.none = No checks yet: place members with loads to see results.
ui.checks.combination = Combination
ui.analysis.header = Solver { $solver } · revision { $rev } · self-weight included in case G
ui.analysis.n = N (compression +)
ui.analysis.v = V max
ui.analysis.m = M max
ui.analysis.deflection = Deflection
ui.history.when = When
ui.history.author = Applied by
ui.history.proposed_by = Proposed by
ui.history.origin = Origin
ui.history.intent = Intent
ui.history.ops = Ops
ui.history.now = now
ui.history.minutes = { $n } min ago
ui.history.hours = { $n } h ago
ui.history.days = { $n } days ago
ui.proposals.none = No pending proposals. Agents connected over MCP (propose mode) show up here.
ui.proposals.stale = stale: the model changed since it was proposed
ui.proposals.errors = ⛔ would introduce { $n } consistency error(s)
ui.proposals.preview = Preview
ui.proposals.apply = Apply
ui.proposals.reject = Reject
ui.form.member.title = Place member
ui.form.member.submit = Place
ui.form.member.hint = The window stays open for consecutive placements.
ui.form.kind = Type
ui.form.steel = Steel
ui.form.concrete = Concrete
ui.form.position = Position
ui.form.base = Base
ui.form.top = Top
ui.form.level.title = New level
ui.form.level.submit = Create level
ui.form.elevation = Elevation
ui.form.load.title = Distributed load
ui.form.load.submit = Apply load
ui.form.load.q = Value (gravity)
ui.form.load.hint = Uniform line load; gravity (positive downwards) or horizontal along X/Y (wind on columns).
ui.form.element = Element
ui.form.case = Case
ui.level.ground = Ground floor
ui.level.floor = Floor
ui.palette.hint = Type a command: beam, column, load, level…
ui.palette.select_first = Select an element and edit it in the properties panel.
ui.intent.delete = Delete { $element }
ui.intent.rename = Rename { $element } to { $name }
ui.intent.section = Change section of { $element } to { $section }
ui.intent.load = Load on { $element }
ui.intent.member = Place { $element }
ui.intent.level = Create level { $name }
ui.status.committed = rev { $rev }: { $intent }
ui.status.applied = Proposal applied (rev { $rev }): { $intent }
ui.status.rejected = Proposal rejected.
ui.status.opened = Opened: { $file }
ui.status.created = Created: { $file }
ui.status.saved = Saved: { $file }
ui.status.example = Example loaded in memory. Use Save as… to keep it.
ui.status.reloaded = Reloaded from disk (rev { $rev }): the file was changed by the CLI or an agent.
ui.status.unsaved = (unsaved)
ui.status.previewing = Previewing proposal { $token }
ui.err.disk_conflict = The file was changed by another process. It was reloaded; repeat the operation.
ui.err.column_levels = The top level must be above the base.

## Ribbon
ui.ribbon.tab.model = Model
ui.ribbon.tab.analyze = Analyze
ui.ribbon.tab.view = View
ui.ribbon.tab.collaborate = Collaborate
ui.ribbon.group.project = Project
ui.ribbon.group.levels = Levels
ui.ribbon.group.members = Members
ui.ribbon.group.loads = Loads
ui.ribbon.group.edit = Edit
ui.ribbon.group.analysis = Analysis
ui.ribbon.group.design = Design
ui.ribbon.group.model_check = Model check
ui.ribbon.group.colors = Colors
ui.ribbon.group.views = Views
ui.ribbon.group.display = Display
ui.ribbon.group.interface = Interface
ui.ribbon.group.agents = AI agents
ui.ribbon.group.audit = Audit
ui.rb.new = New
ui.rb.open = Open
ui.rb.save_as = Save as
ui.rb.example = Example
ui.rb.level = Level
ui.rb.beam = Beam
ui.rb.column = Column
ui.rb.brace = Brace
ui.rb.load = Line|load
ui.rb.delete = Delete
ui.rb.palette = Commands
ui.rb.results = Forces
ui.rb.check_steel = Steel|NBR 8800
ui.rb.check_concrete = Concrete|NBR 6118
ui.rb.all_checks = All|checks
ui.rb.issues = Issues
ui.rb.fit = Zoom fit
ui.rb.proposals = Proposals
ui.rb.connect = Connect|agent
ui.rb.history = History
ui.checks.all = All
ui.connect.title = Connect an AI agent
ui.connect.save_first = Save the project to a .stcad file first (Save as…).
ui.connect.copy = Copy command
ui.connect.copied = Command copied to the clipboard.
ui.connect.modes = Modes: read-only, propose (default: the agent proposes and you approve here), autonomous (the agent applies changes itself).

## Selection, diagrams and legend
ui.ribbon.tab.selection = Selection
ui.ribbon.group.select = Select
ui.ribbon.group.navigate = Navigate
ui.ribbon.group.diagrams = Diagrams (ULS)
ui.rb.select_similar = Similar
ui.rb.select_kind = Same kind
ui.rb.select_clear = Clear selection
ui.rb.zoom_selection = Zoom to|selection
ui.rb.moment = Moment|M
ui.rb.shear = Shear|V
ui.rb.axial = Axial|N
ui.sel.count = { $n } elements
ui.sel.varies = (varies)
ui.sel.mixed = Mixed materials: change sections per group.
ui.legend.utilization = Utilization ratio
ui.legend.not_checked = not checked
ui.legend.moment = Bending moment M (ULS)
ui.legend.shear = Shear force V (ULS)
ui.legend.axial = Axial force N (ULS)

## Grid and 2D views
ui.ribbon.group.views2d = 2D views
ui.rb.plan = Plan
ui.rb.elevation = Elevation
ui.rb.axes = Grid
ui.tree.views = Views
ui.tree.plans = Plans
ui.tree.elevations = Elevations
ui.tree.no_grids = Create grid lines to get elevations.
ui.tree.axis = Grid { $name }
ui.tool.hint_start = Click the start point (snaps to grids and member ends).
ui.tool.hint_end = Click the end point. Esc ends the chain.
ui.tool.hint_column = Click the column position: it rises from the level below up to this one.
ui.tool.finish = Finish (Esc)
ui.err.column_two_levels = Create at least two levels to place columns in plan.
ui.err.brace_in_elevation = Place braces in an elevation (view along a grid line).
ui.grid.title = Structural grid
ui.grid.help = First number = start, then spacings (m). n*s repeats: 0 3*6 4.5
ui.grid.x = X lines (1, 2, 3…)
ui.grid.y = Y lines (A, B, C…)
ui.grid.create = Create grid
ui.grid.existing = Existing grid lines (click to delete)
ui.grid.delete_hint = Delete this grid line
ui.intent.grid = Create structural grid
ui.intent.delete_grid = Delete grid line { $name }

## Direct editing
ui.intent.move = Edit geometry of { $element }
ui.cancel = Cancel

## Calculation records
report.combination = Combination
report.title = Design check report
report.disclaimer = Simplified checks with declared assumptions (StructureCraft is at an early stage). Do not use for real projects without review by a licensed engineer.
report.max_ratio = highest ratio
report.checks = Check summary
report.records = Calculation records
step.zx = Plastic modulus (major axis)
step.fy = Steel yield strength
step.gamma_a1 = Resistance factor γa1
step.mpl = Plastic moment
step.mrd = Design bending resistance
step.depth = Section depth
step.tw = Web thickness
step.aw = Shear area
step.vpl = Plastic shear force
step.vrd = Design shear resistance
step.span = Span
step.deflection = Deflection (quasi-permanent combination)
step.deflection_limit = Deflection limit
step.area = Gross area
step.i_minor = Second moment of area (minor axis)
step.buckling_length = Buckling length
step.ne = Elastic buckling force
step.lambda0 = Reduced slenderness
step.chi = Buckling reduction factor
step.nrd = Design compression resistance
step.width = Section width
step.height = Section height
step.effective_depth = Effective depth
step.fck = Characteristic concrete strength
step.fcd = Design concrete strength
step.xlim = Neutral axis limit (ductility)
step.mlim = Limiting moment for single reinforcement
step.md = Design bending moment
step.neutral_axis = Neutral axis depth
step.lever_arm = Lever arm
step.fyd = Design reinforcement strength
step.as_calc = Calculated reinforcement
step.as_min = Minimum flexural reinforcement
step.as_req = Required reinforcement
step.as_prov = Provided reinforcement (bottom)
step.alpha_v2 = Concrete effectiveness factor
step.vrd2 = Strut shear resistance
step.ecs = Secant modulus of elasticity
step.ac = Concrete area
step.as_min_column = Minimum longitudinal reinforcement (assumed)
step.sigma_s = Reinforcement stress
step.nrd_concrete = Design axial resistance

## Check report
ui.checks.near = Ratio > 0.90
ui.checks.failing = Failing
ui.checks.click_hint = Click a check to see its calculation record.
ui.report.no_steps = This design code gave no calculation record.
ui.report.copy = Copy as text
ui.report.hint = Values in your units; symbols as in the code.
ui.ribbon.group.report = Report
ui.rb.report = Report|HTML

## Workspaces
ui.ws.br.name = Brazil — ABNT
ui.ws.br.desc = NBR 8800 (steel), NBR 6118 (concrete), NBR 8681 combinations, SI/MKS units, W shapes.
ui.ws.us.name = United States — ASCE/AISC/ACI
ui.ws.us.desc = ASCE 7 (LRFD) combinations, US customary units, W shapes, A992 steel. ACI 318 not implemented yet.
ui.ws.eu.name = Europe — Eurocodes
ui.ws.eu.desc = EN 1990 combinations, IPE/HEA shapes, S235–S355 steel, C30/37 classes. EC2 not implemented yet.
ui.ws.in.name = India — IS codes
ui.ws.in.desc = IS 875/IS 456 combinations, E250/E350 steel, M20–M40 concrete. IS 800 and IS 456 not implemented yet.
ui.ws.title = Workspace
ui.ws.choose = Choose the regional workspace: design codes, combinations, units and catalogs.
ui.ws.codes = Design codes
ui.ws.planned = Planned (not implemented yet)
ui.ws.combinations = Combinations
ui.ws.none = No design code implemented in this workspace yet — modeling, combinations and analysis work; checks await contributions.
ui.ws.unknown = The file asks for workspace '{ $id }', unknown to this version. Using { $fallback }.

## Frame solver
check.reinforcement_top = Hogging As required vs provided (top)
note.bending_not_combined = The column carries frame moments; combined axial and bending (N + M) is not checked yet.
step.effective_depth_top = Effective depth (top bars)
step.md_neg = Design hogging moment
step.as_prov_top = Provided reinforcement (top)
ui.rb.solver_frame = 3D frame — fixed bases
ui.rb.solver_pinned = 3D frame — pinned bases
ui.rb.solver_simple = Simple spans (didactic)
ui.analysis.m_pos = M+ (sagging)
ui.analysis.m_neg = M− (hogging)

## Rotation and releases
ui.props.rotation = Rotation
ui.props.release_start = Start connection
ui.props.release_end = End connection
ui.rel.rigid = Rigid
ui.rel.pinned = Pinned
ui.rel.major = Major axis released
ui.rel.minor = Minor axis released
ui.form.pinned = Pinned ends
ui.sel.rotate90 = Rotate 90°
ui.sel.pin_all = Pin the ends
ui.sel.rigid_all = Rigid connections
ui.intent.rotate = Rotate { $element } ({ $deg }°)
ui.intent.releases = Connections of { $element }

## Combined axial and bending
check.combined = Combined axial and bending (N + M)
check.oblique_bending = Axial and biaxial bending (N + Mx + My)
note.zy_estimated = Minor-axis plastic modulus estimated from the shape's geometry.
note.envelope_moments = The combination's largest moments are taken together even where they occur at different points (conservative).
step.n_sd = Design axial force
step.n_ratio = Axial force ratio
step.mx_sd = Design moment, major axis
step.my_sd = Design moment, minor axis
step.zy = Plastic modulus (minor axis)
step.my_rd = Design bending resistance, minor axis
step.interaction = Interaction equation
step.limit = Limit
step.d_prime = Bar distance from the face
step.m1d_min = Minimum first-order moment
step.mrd_x = Resisting moment, major axis (with Nd)
step.mrd_y = Resisting moment, minor axis (with Nd)

## Loads
ui.load.member = Member load
ui.load.nodal = Nodal (point)
ui.load.new_case = New case
ui.load.direction = Direction
ui.load.gravity = Gravity
ui.load.position = Position (joint)
ui.load.force = Force
ui.load.nodal_hint = Global force at a joint (member end). Horizontal forces test the bracing.
ui.nature.permanent = permanent
ui.nature.variable = variable
ui.nature.wind = wind
ui.nature.accidental = accidental
ui.intent.load_case = Create load case { $case }
ui.intent.nodal_load = Nodal load ({ $case })

## Exports
ui.action.export_ifc = Export IFC…
ui.action.export_dxf = Export DXF (current view)…
ui.err.dxf_needs_2d = Open a plan or an elevation to export DXF.

## Lateral-torsional and local buckling
note.lb_member_length = Unbraced length Lb = member length (set steel.design.lb where the member is braced).
note.cb_one = Moment gradient factor Cb = 1.0 (conservative).
note.slender_web = Slender web (h/tw > 5.70√(E/fy)): Annex H not implemented.
step.mr = Moment at first yield
step.lb = Unbraced length
step.cb = Moment gradient factor
step.lambda_ltb = Slenderness for LTB
step.lambda_p = Plastic slenderness limit
step.lambda_r = Inelastic slenderness limit
step.m_flt = LTB resistance
step.lambda_flange = Flange slenderness
step.m_flm = Flange local buckling resistance
step.lambda_web = Web slenderness
step.m_fla = Web local buckling resistance
ui.props.lb = Unbraced length Lb
ui.props.lb_hint = Distance between lateral braces of the compression flange; L = member length.
ui.intent.bracing = Lateral bracing of { $element }

## AISC 360 and EN 1993-1-1
note.no_slender_elements = No slender elements in compression (E7 not checked).
note.deflection_total = L/360 limit applied to the service combination deflection.
note.class4 = Class 4 section: EN 1993-1-5 not implemented.
note.linear_interaction = Linear N + M interaction (conservative) instead of the 6.3.3 k factors.
note.deflection_national_annex = L/250 limit (usual value; check the National Annex).
step.lp = Limiting plastic length
step.lr = Limiting inelastic length
step.phi = Resistance factor
step.slenderness = Slenderness
step.fe = Elastic buckling stress
step.fcr = Critical stress
step.mcr = Elastic critical LTB moment
step.alpha = Imperfection factor
step.class = Cross-section class

## ACI 318-19 / EN 1992-1-1 (concrete, other workspaces)
check.flexure_bottom = Flexure, sagging (bottom bars)
check.flexure_top = Flexure, hogging (top bars)
note.below_minimum_steel = Provided reinforcement is below the code minimum.
note.ductility_exceeded = Neutral axis depth exceeds the ductility limit (x/d > 0.45); strength not credited.
note.no_bars_at_face = No bars provided at the tension face.
note.vc_simplified = Simplified concrete shear strength (axial force neglected).
step.av = Stirrup area per spacing
step.beta1 = Stress block depth factor
step.block_depth = Stress block depth
step.eps_t = Net tensile strain
step.k_size = Size effect factor
step.rho = Longitudinal reinforcement ratio
step.stirrup = Stirrup diameter
step.vc = Concrete shear strength
step.vs = Stirrup shear strength
step.x_over_d = Relative neutral axis depth
note.as_assumed_aci = No column bars given: longitudinal reinforcement of 1 % of Ag assumed.
note.as_assumed_ec2 = No column bars given: longitudinal reinforcement of 0.2 % of Ac assumed.
note.bars_lumped_faces = Column bars lumped half on each face (side bars not counted separately).
note.column_bars_provided = Provided column bars used.
note.linear_load_contour = Biaxial bending with a linear load contour (α = 1, conservative).
note.min_eccentricity_ec2 = Minimum eccentricity e0 = max(h/30; 20 mm) applied about each axis.
note.phi_compression_controlled = φ = 0.65 (compression-controlled) used on the whole interaction curve (conservative).
note.theta_variable = Variable strut inclination, best angle within 1 ≤ cot θ ≤ 2.5.
step.as_column = Column longitudinal reinforcement
step.biaxial_exponent = Biaxial bending exponent
step.cot_theta = Strut inclination cot θ
step.e0 = Minimum eccentricity
step.p0 = Nominal axial strength

## IS 800 / IS 456 (India)
note.as_assumed_is456 = No column bars given: longitudinal reinforcement of 0.8 % of Ag assumed.
note.linear_interaction_is800 = Linear P + M interaction (conservative) instead of the 9.3.2.2 factors.
note.over_reinforced = Over-reinforced section (xu > xu,max): strength limited to Mu,lim.
note.slender_section = Slender section (class 4): not covered.
note.tau_c_formula = τc from the closed form of Table 19 used in SP 16.
step.beta_b = Section factor βb
step.fcc = Elastic buckling stress
step.mrd_ltb = Lateral-torsional buckling strength
step.tau_c = Concrete shear stress τc

## Column slenderness (second-order effects)
note.additional_moment_k1 = Additional moments without the reduction factor k (k = 1, conservative).
note.braced_column = Braced (non-sway) column: local second-order effects only.
note.creep_not_included = Creep not included in the curvature (Kφ = 1).
note.slenderness_over_90 = Slenderness above 90: the approximate method does not apply (not checked).
step.alpha_b = Equivalent moment factor αb
step.cm = Equivalent moment factor Cm
step.delta = Moment magnifier δ
step.ei_eff = Effective flexural stiffness
step.imperfection = Geometric imperfection eccentricity
step.kr = Curvature correction factor Kr
step.lambda1 = Slenderness limit
step.m1d_a = First-order design moment
step.m2d = Second-order moment
step.md_tot = Total design moment
step.nu = Relative axial force ν

## Steel connections
cmd.create_connection = Create steel connection
check.anchor_shear = Anchor rod shear
check.base_plate_bending = Base plate bending (thickness)
check.bolt_bearing_plate = Bolt bearing on the plate
check.bolt_bearing_web = Bolt bearing on the beam web
check.bolt_shear = Bolt shear
check.concrete_bearing = Concrete bearing under the base plate
check.plate_shear_rupture = Plate shear rupture (net section)
check.plate_shear_yield = Plate shear yielding (gross section)
check.weld = Fillet welds
note.base_plate_axial = Base plate checked for axial compression and shear; base moment not considered.
note.bolt_group_elastic = Bolt group by the elastic method, with the eccentricity from the support face.
note.end_plate_shear_only = The member end is not released: the end plate is checked for shear only.
note.fc_default = Foundation concrete strength not given: 25 MPa assumed.
note.lever_default = Bolt line 50 mm from the support face assumed.
note.no_friction = Shear carried by the anchor rods alone (no friction).
note.web_far_from_edges = Beam web bearing with the bolts far from the web edges.
note.weld_two_sides = Fillet welds on both sides of the plate, carrying the shear only.
step.bearing_rd = Bearing resistance per bolt
step.bearing_strength = Concrete bearing strength
step.bolt_count = Number of bolts
step.bolt_force = Force on the most loaded bolt
step.bolt_shear_rd = Shear resistance per bolt
step.edge_distance = Edge distance across the force
step.end_distance = End distance in the force direction
step.fc = Concrete strength
step.lever = Bolt line eccentricity
step.net_area = Net shear area
step.plate_height = Plate height
step.plate_thickness = Plate thickness
step.plate_thickness_req = Required plate thickness
step.pressure = Bearing pressure
step.projection = Cantilever projection
step.v_sd = Design shear at the member end
step.web_thickness = Web thickness
step.weld_area = Weld throat area
step.weld_rd = Weld resistance
ui.props.connection = Connection
ui.props.template = Template
ui.props.connects = Connects
ui.props.plate = Plate
ui.props.bolts = Bolts

## Slabs (grillage)
cmd.create_slab = Create slab
check.slab_bottom_x = Slab bending, bottom bars along X
check.slab_bottom_y = Slab bending, bottom bars along Y
check.slab_top_x = Slab bending, top bars along X
check.slab_top_y = Slab bending, top bars along Y
note.slab_grillage = Slab analysed by the grillage analogy (moments per metre averaged over 1 m bands, no Poisson coupling).
note.slab_as_min_assumed = No slab bars given: the code minimum reinforcement is assumed.
step.as_slab = Reinforcement per metre
step.m_slab = Design moment per metre

## Material list
report.materials = Material list
bom.steel = Steel members
bom.concrete = Concrete
bom.rebar = Reinforcement
bom.plates = Connection plates
bom.bolts = Bolts and anchor rods
bom.grade = Grade
bom.profile = Profile
bom.class = Class
bom.element = Elements
bom.connection = Connection
bom.standard = Standard
bom.kind.beams = beams
bom.kind.columns = columns
bom.kind.braces = braces
bom.kind.slabs = slabs
bom.total_steel = Steel
bom.total_plates = Plates
bom.total_concrete = Concrete
bom.total_rebar = Reinforcement
bom.note = Net quantities: member lengths between nodes, bars from the bar schedule (no laps or anchorages; stirrups and ties with two hooks), no waste.

## Report traceability
report.trace = Traceability
report.fingerprint = Model fingerprint (SHA-256)
report.revision = Model revision
report.workspace = Workspace
report.solver = Solver
report.codes = Design codes
report.verify_hint = Check that this report matches a project with: stcad report project.stcad --verify report.html
report.last_change = Last changed in rev { $rev } by { $author }: { $intent }

## Footings
cmd.create_footing = Create footing
check.soil_bearing = Soil bearing pressure
check.footing_flexure_x = Footing bending, bars along X
check.footing_flexure_y = Footing bending, bars along Y
check.punching = Punching shear
note.soil_meyerhof = Soil pressure on the effective area (B − 2ex)·(L − 2ey), characteristic (rare) service combination, footing weight included.
note.punching_centric = Centric punching (moment transfer not included); soil reaction inside the perimeter deducted.
step.eccentricity = Load eccentricity
step.footing_weight = Footing self-weight
step.soil_allowable = Allowable soil pressure
step.perimeter = Control perimeter
step.v_punch = Punching force
step.v_stress = Punching shear stress
step.v_stress_rd = Punching shear strength
step.size_factor = Size effect factor λs
step.ks = Column shape factor ks
bom.kind.footings = footings
ui.connect.host = Host agents in this app (single writer)
ui.connect.host_hint = While on, `stcad mcp` on this project relays to the app: agents work on what you see, their proposals appear at once, and only the app writes the file.
ui.connect.hosting = Hosting · { $count } agent(s) connected
check.slab_punching = Slab punching around a column
note.punching_slab = Flat-slab punching: control perimeter cut to the slab at edges and corners, slab load inside it not deducted, moment transfer not included.
note.punching_rho_min = No top bars in both directions: ρ = 0.15 % assumed for the punching strength.
step.perimeter_fraction = Perimeter inside the slab
check.as_min_column = Minimum column reinforcement
report.schedule = Bar schedule
report.mark = Mark
report.role = Bars
note.demo_plugin = Example plugin (protocol demonstration, not a design code).
step.stress = Stress
step.allowable_stress = Allowable stress
step.w_el = Elastic section modulus
