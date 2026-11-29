# pt-BR — terminologia alinhada às normas ABNT e ao vocabulário usual de escritórios brasileiros.

## Problemas de consistência
issue.none = Nenhum problema de consistência.
issue.zero_length = O elemento { $element } tem comprimento nulo.
issue.missing_level = O elemento { $element } referencia um pavimento inexistente.
issue.bad_area = O elemento { $element } tem contorno ou espessura inválidos.
issue.dangling_ref = { $element } referencia a entidade inexistente { $target }.
issue.duplicate_name = A marca { $name } está em mais de um elemento.
issue.duplicate_grid = O nome de eixo { $name } está em mais de uma linha da grade.
issue.nodal_load_off_node = A carga nodal { $load } não está em um nó (extremidade de barra) e será ignorada na análise.
issue.unknown_case = O caso de carga { $case } não existe.

## Verificações
check.bending = Flexão
check.shear = Cisalhamento
check.deflection = Flecha
check.compression = Compressão (flambagem por flexão)
check.bending_ductility = Flexão (ductilidade x/d ≤ 0,45)
check.reinforcement = As necessária × existente
check.shear_strut = Cisalhamento (biela VRd2)
check.axial = Compressão centrada

## Hipóteses (exibidas ao usuário — nunca esconder simplificações)
note.braced_compact = Seção compacta e contida lateralmente (FLT não verificada).
note.web_compact = Alma compacta (Cv = 1).
note.q_equal_one = Sem flambagem local (Q = 1,0).
note.k_equal_one = Coeficiente de flambagem K = 1,0.
note.single_reinforcement = Armadura simples.
note.as_required_reported = Armadura não definida: informada a As necessária.
note.elastic_uncracked = Flecha elástica sem fissuração e sem fluência — preliminar.
note.no_slenderness = Excentricidade mínima e efeitos de 2ª ordem não considerados.
note.no_second_order = Efeitos de 2ª ordem (esbeltez) não considerados.
note.as_min_assumed = Adotada armadura longitudinal mínima (0,4% Ac).

## Status
status.pass = OK
status.fail = NÃO PASSA
status.na = N/A

## Relatórios
report.element = Elemento
report.check = Verificação
report.demand = Solicitante
report.capacity = Resistente
report.utilization = Taxa
report.status = Status
report.clause = Item
report.solver = Solver
report.assumptions = Hipóteses:
report.summary = { $total } verificações, { $fail } reprovadas.

## Comandos (command palette)
cmd.add_nodal_load = Carga nodal
cmd.create_load_case = Criar caso de carga
cmd.delete_load = Excluir carga
cmd.set_rotation = Girar seção da barra
cmd.set_releases = Definir rótulas da barra
cmd.set_axis = Mover pontos da barra
cmd.create_grid_line = Criar eixo da grade
cmd.delete_grid_line = Excluir eixo da grade
cmd.create_level = Criar pavimento
cmd.create_member = Lançar barra (viga/pilar/diagonal)
cmd.set_section = Trocar seção
cmd.rename = Renomear / definir marca
cmd.delete_element = Excluir elemento
cmd.add_member_load = Lançar carga distribuída
cmd.set_extension = Definir dados de domínio (armadura, …)
cmd.analyze = Processar análise
cmd.check = Verificar / dimensionar
cmd.validate = Validar modelo
cmd.undo = Desfazer
cmd.redo = Refazer

## Interface gráfica (structurecraft)
ui.menu.file = Arquivo
ui.menu.edit = Editar
ui.menu.model = Modelo
ui.menu.analysis = Análise
ui.menu.view = Exibir
ui.menu.settings = Configurações
ui.menu.help = Ajuda
ui.menu.recent = Recentes
ui.recent.none = Nenhum projeto recente
ui.action.new = Novo projeto…
ui.action.open = Abrir…
ui.action.example = Abrir exemplo (pórtico misto)
ui.action.save_as = Salvar como…
ui.action.close = Fechar projeto
ui.action.quit = Sair
ui.action.undo = Desfazer
ui.action.redo = Refazer
ui.action.delete = Excluir elemento
ui.action.palette = Comandos
ui.action.level = Novo pavimento…
ui.action.beam = Lançar viga…
ui.action.column = Lançar pilar…
ui.action.brace = Lançar contraventamento…
ui.action.load = Carga distribuída…
ui.action.analyze = Resultados da análise
ui.action.check = Verificar (NBR 8800 / NBR 6118)
ui.action.validate = Problemas de consistência
ui.tool.level = + Pavimento
ui.tool.beam = ━ Viga
ui.tool.column = ▮ Pilar
ui.tool.load = ↓ Carga
ui.view.iso = Isométrica
ui.view.front = Frontal
ui.view.side = Lateral
ui.view.top = Superior
ui.view.fit = Enquadrar tudo
ui.view.grid = Grade e pavimentos
ui.view.loads = Cargas
ui.view.labels = Marcas
ui.view.color_material = Material
ui.view.color_ratio = Taxa de utilização
ui.settings.language = Idioma
ui.settings.units = Unidades
ui.settings.theme = Tema
ui.help.navigation = Botão direito: orbitar · Botão do meio ou Shift+direito: deslocar · Roda: zoom · Clique: selecionar · Duplo clique ou F: enquadrar · Ctrl+K: comandos
ui.help.navigation_short = Dir.: orbitar · Meio: deslocar · Roda: zoom · F: enquadrar · Ctrl+K: comandos
ui.help.agents = Agentes de IA propõem mudanças pelo MCP; elas aparecem na aba Propostas para você revisar:
ui.help.repo = Código-fonte no GitHub
ui.welcome.tagline = Modelagem, análise e dimensionamento de estruturas de aço e concreto
ui.welcome.drop = Você também pode arrastar um arquivo .stcad para esta janela.
ui.file.filter = Projeto StructureCraft
ui.new.title = Novo projeto
ui.new.submit = Escolher local e criar…
ui.new.default_name = Novo projeto
ui.example.name = Pórtico misto (exemplo)
ui.example.intent = Carregar exemplo de pórtico misto
ui.tree.filter = Filtrar por marca ou seção…
ui.tree.no_level = Sem pavimento
ui.kind.beam = Viga
ui.kind.column = Pilar
ui.kind.brace = Contraventamento
ui.kind.slab = Lajes
ui.kind.footing = Sapatas
ui.kind.plate = Chapas
ui.kind.connection = Ligação
ui.kind.member = Barra
ui.kind.other = Elemento
ui.props.project = Projeto
ui.props.name = Nome
ui.props.file = Arquivo
ui.props.revision = Revisão
ui.props.load_cases = Casos de carga
ui.props.codes = Normas
ui.props.hint = Selecione um elemento no viewport ou na árvore para ver e editar suas propriedades.
ui.props.mark = Marca
ui.props.material = Material
ui.props.section = Seção
ui.props.level = Pavimento
ui.props.length = Comprimento
ui.props.start = Início
ui.props.end = Fim
ui.props.reinforcement = Armadura
ui.props.bottom = Inferior
ui.props.top = Superior
ui.props.stirrups = Estribos
ui.props.longitudinal = Barras longitudinais
ui.props.ties = Estribos
ui.props.cover = cobrimento
ui.props.loads = Cargas
ui.props.no_loads = Sem cargas aplicadas (o peso próprio entra no caso G).
ui.props.checks = Verificações
ui.apply = Aplicar
ui.add = Adicionar
ui.tab.checks = Verificações
ui.tab.analysis = Análise
ui.tab.issues = Problemas
ui.tab.history = Histórico
ui.tab.proposals = Propostas
ui.checks.none = Nenhuma verificação: lance barras com cargas para ver os resultados.
ui.checks.combination = Combinação
ui.analysis.header = Solver { $solver } · revisão { $rev } · peso próprio incluído no caso G
ui.analysis.n = N (compressão +)
ui.analysis.v = V máx.
ui.analysis.m = M máx.
ui.analysis.deflection = Flecha
ui.history.when = Quando
ui.history.author = Aplicado por
ui.history.proposed_by = Proposto por
ui.history.origin = Origem
ui.history.intent = Intenção
ui.history.ops = Ops
ui.history.now = agora
ui.history.minutes = há { $n } min
ui.history.hours = há { $n } h
ui.history.days = há { $n } dias
ui.proposals.none = Nenhuma proposta pendente. Agentes conectados via MCP (modo propose) aparecem aqui.
ui.proposals.stale = obsoleta: o modelo mudou desde a proposta
ui.proposals.errors = ⛔ introduziria { $n } erro(s) de consistência
ui.proposals.preview = Visualizar
ui.proposals.apply = Aplicar
ui.proposals.reject = Rejeitar
ui.form.member.title = Lançar barra
ui.form.member.submit = Lançar
ui.form.member.hint = A janela fica aberta para lançamentos seguidos.
ui.form.kind = Tipo
ui.form.steel = Aço
ui.form.concrete = Concreto
ui.form.position = Posição
ui.form.base = Base
ui.form.top = Topo
ui.form.level.title = Novo pavimento
ui.form.level.submit = Criar pavimento
ui.form.elevation = Cota
ui.form.load.title = Carga distribuída
ui.form.load.submit = Aplicar carga
ui.form.load.q = Valor (gravidade)
ui.form.load.hint = Carga linear uniforme; gravidade (positiva para baixo) ou horizontal em X/Y (vento em pilares).
ui.form.element = Elemento
ui.form.case = Caso
ui.level.ground = Térreo
ui.level.floor = Pavimento
ui.palette.hint = Digite um comando: viga, pilar, carga, pavimento…
ui.palette.select_first = Selecione um elemento e edite-o no painel de propriedades.
ui.intent.delete = Excluir { $element }
ui.intent.rename = Renomear { $element } para { $name }
ui.intent.section = Trocar seção de { $element } para { $section }
ui.intent.load = Carga em { $element }
ui.intent.member = Lançar { $element }
ui.intent.level = Criar pavimento { $name }
ui.status.committed = rev { $rev }: { $intent }
ui.status.applied = Proposta aplicada (rev { $rev }): { $intent }
ui.status.rejected = Proposta rejeitada.
ui.status.opened = Aberto: { $file }
ui.status.created = Criado: { $file }
ui.status.saved = Salvo: { $file }
ui.status.example = Exemplo carregado na memória. Use Salvar como… para mantê-lo.
ui.status.reloaded = Recarregado do disco (rev { $rev }): o arquivo foi alterado pela CLI ou por um agente.
ui.status.unsaved = (não salvo)
ui.status.previewing = Pré-visualizando proposta { $token }
ui.err.disk_conflict = O arquivo foi alterado por outro processo. Ele foi recarregado; repita a operação.
ui.err.column_levels = O pavimento do topo precisa estar acima da base.

## Ribbon
ui.ribbon.tab.model = Modelo
ui.ribbon.tab.analyze = Análise
ui.ribbon.tab.view = Exibir
ui.ribbon.tab.collaborate = Colaborar
ui.ribbon.group.project = Projeto
ui.ribbon.group.levels = Pavimentos
ui.ribbon.group.members = Barras
ui.ribbon.group.loads = Cargas
ui.ribbon.group.edit = Editar
ui.ribbon.group.analysis = Análise
ui.ribbon.group.design = Dimensionamento
ui.ribbon.group.model_check = Consistência
ui.ribbon.group.colors = Cores
ui.ribbon.group.views = Vistas
ui.ribbon.group.display = Exibição
ui.ribbon.group.interface = Interface
ui.ribbon.group.agents = Agentes de IA
ui.ribbon.group.audit = Auditoria
ui.rb.new = Novo
ui.rb.open = Abrir
ui.rb.save_as = Salvar como
ui.rb.example = Exemplo
ui.rb.level = Pavimento
ui.rb.beam = Viga
ui.rb.column = Pilar
ui.rb.brace = Contraven-|tamento
ui.rb.load = Carga|distribuída
ui.rb.delete = Excluir
ui.rb.palette = Comandos
ui.rb.results = Esforços
ui.rb.check_steel = Aço|NBR 8800
ui.rb.check_concrete = Concreto|NBR 6118
ui.rb.all_checks = Todas as|verificações
ui.rb.issues = Problemas
ui.rb.fit = Enquadrar
ui.rb.proposals = Propostas
ui.rb.connect = Conectar|agente
ui.rb.history = Histórico
ui.checks.all = Todas
ui.connect.title = Conectar um agente de IA
ui.connect.save_first = Salve o projeto em um arquivo .stcad primeiro (Salvar como…).
ui.connect.copy = Copiar comando
ui.connect.copied = Comando copiado para a área de transferência.
ui.connect.modes = Modos: read-only (só leitura), propose (padrão: o agente propõe e você aprova aqui), autonomous (o agente aplica sozinho).

## Selection, diagrams and legend
ui.ribbon.tab.selection = Seleção
ui.ribbon.group.select = Selecionar
ui.ribbon.group.navigate = Navegar
ui.ribbon.group.diagrams = Diagramas (ELU)
ui.rb.select_similar = Semelhantes
ui.rb.select_kind = Mesmo tipo
ui.rb.select_clear = Limpar seleção
ui.rb.zoom_selection = Enquadrar|seleção
ui.rb.moment = Momento|M
ui.rb.shear = Cortante|V
ui.rb.axial = Normal|N
ui.sel.count = { $n } elementos
ui.sel.varies = (varia)
ui.sel.mixed = Seleção com materiais diferentes: troque a seção por grupo.
ui.legend.utilization = Taxa de utilização
ui.legend.not_checked = não verificado
ui.legend.moment = Momento fletor M (ELU)
ui.legend.shear = Força cortante V (ELU)
ui.legend.axial = Força normal N (ELU)

## Grid and 2D views
ui.ribbon.group.views2d = Vistas 2D
ui.rb.plan = Planta
ui.rb.elevation = Elevação
ui.rb.axes = Eixos
ui.tree.views = Vistas
ui.tree.plans = Plantas
ui.tree.elevations = Elevações
ui.tree.no_grids = Crie eixos para ter elevações.
ui.tree.axis = Eixo { $name }
ui.tool.hint_start = Clique no ponto inicial (snap nos eixos e extremidades).
ui.tool.hint_end = Clique no ponto final. Esc encerra a sequência.
ui.tool.hint_column = Clique na posição do pilar: ele vai do pavimento de baixo até este.
ui.tool.finish = Concluir (Esc)
ui.err.column_two_levels = Crie ao menos dois pavimentos para lançar pilares na planta.
ui.err.brace_in_elevation = Lance contraventamentos numa elevação (vista de um eixo).
ui.grid.title = Eixos da grade
ui.grid.help = Primeiro número = início; depois os espaçamentos (m). n*s repete: 0 3*6 4,5
ui.grid.x = Eixos X (1, 2, 3…)
ui.grid.y = Eixos Y (A, B, C…)
ui.grid.create = Criar eixos
ui.grid.existing = Eixos existentes (clique para excluir)
ui.grid.delete_hint = Excluir este eixo
ui.intent.grid = Criar eixos da grade
ui.intent.delete_grid = Excluir eixo { $name }

## Direct editing
ui.intent.move = Editar geometria de { $element }
ui.cancel = Cancelar

## Calculation records
report.combination = Combinação
report.title = Memorial de verificações
report.disclaimer = Verificações simplificadas com hipóteses declaradas (StructureCraft em estágio inicial). Não use em projeto real sem revisão por engenheiro habilitado.
report.max_ratio = maior taxa
report.checks = Resumo das verificações
report.records = Memória de cálculo
step.zx = Módulo plástico (eixo de maior inércia)
step.fy = Resistência ao escoamento do aço
step.gamma_a1 = Coeficiente de ponderação γa1
step.mpl = Momento de plastificação
step.mrd = Momento fletor resistente de cálculo
step.depth = Altura da seção
step.tw = Espessura da alma
step.aw = Área efetiva de cisalhamento
step.vpl = Força cortante de plastificação
step.vrd = Força cortante resistente de cálculo
step.span = Vão
step.deflection = Flecha (combinação quase permanente)
step.deflection_limit = Flecha limite
step.area = Área bruta
step.i_minor = Momento de inércia (eixo de menor inércia)
step.buckling_length = Comprimento de flambagem
step.ne = Força axial de flambagem elástica
step.lambda0 = Índice de esbeltez reduzido
step.chi = Fator de redução associado à compressão
step.nrd = Força axial de compressão resistente de cálculo
step.width = Largura da seção
step.height = Altura da seção
step.effective_depth = Altura útil
step.fck = Resistência característica do concreto
step.fcd = Resistência de cálculo do concreto
step.xlim = Linha neutra limite (ductilidade)
step.mlim = Momento limite para armadura simples
step.md = Momento fletor de cálculo
step.neutral_axis = Profundidade da linha neutra
step.lever_arm = Braço de alavanca
step.fyd = Resistência de cálculo do aço da armadura
step.as_calc = Armadura calculada
step.as_min = Armadura mínima de flexão
step.as_req = Armadura necessária
step.as_prov = Armadura existente (inferior)
step.alpha_v2 = Fator de efetividade do concreto
step.vrd2 = Força cortante resistente da biela
step.ecs = Módulo de elasticidade secante
step.ac = Área de concreto
step.as_min_column = Armadura longitudinal mínima (adotada)
step.sigma_s = Tensão na armadura
step.nrd_concrete = Força normal resistente de cálculo

## Check report
ui.checks.near = Taxa > 0,90
ui.checks.failing = Reprovadas
ui.checks.click_hint = Clique na verificação para ver a memória de cálculo.
ui.report.no_steps = Esta norma não forneceu memória de cálculo.
ui.report.copy = Copiar como texto
ui.report.hint = Valores nas unidades escolhidas; símbolos como na norma.
ui.ribbon.group.report = Relatório
ui.rb.report = Memorial|HTML

## Workspaces
ui.ws.br.name = Brasil — ABNT
ui.ws.br.desc = NBR 8800 (aço), NBR 6118 (concreto), combinações NBR 8681, unidades SI/MKS, perfis W.
ui.ws.us.name = Estados Unidos — ASCE/AISC/ACI
ui.ws.us.desc = Combinações ASCE 7 (LRFD), unidades imperiais, perfis W, aço A992. ACI 318 ainda não implementada.
ui.ws.eu.name = Europa — Eurocódigos
ui.ws.eu.desc = Combinações EN 1990, perfis IPE/HEA, aços S235–S355, classes C30/37. EC2 ainda não implementado.
ui.ws.in.name = Índia — normas IS
ui.ws.in.desc = Combinações IS 875/IS 456, aços E250/E350, concretos M20–M40. IS 800 e IS 456 ainda não implementadas.
ui.ws.title = Workspace
ui.ws.choose = Escolha o workspace regional: normas, combinações, unidades e catálogos.
ui.ws.codes = Normas de dimensionamento
ui.ws.planned = Previstas (ainda não implementadas)
ui.ws.combinations = Combinações
ui.ws.none = Nenhuma norma de dimensionamento implementada neste workspace ainda — análise, combinações e modelagem funcionam; as verificações aguardam contribuições.
ui.ws.unknown = O arquivo pede o workspace '{ $id }', que esta versão não conhece. Usando { $fallback }.

## Frame solver
check.reinforcement_top = As negativa necessária × existente (superior)
note.bending_not_combined = O pilar tem momentos do pórtico; a flexo-compressão (N + M) ainda não é verificada.
step.effective_depth_top = Altura útil (armadura superior)
step.md_neg = Momento fletor negativo de cálculo
step.as_prov_top = Armadura existente (superior)
ui.rb.solver_frame = Pórtico 3D — bases engastadas
ui.rb.solver_pinned = Pórtico 3D — bases rotuladas
ui.rb.solver_simple = Vigas biapoiadas (didático)
ui.analysis.m_pos = M+ (positivo)
ui.analysis.m_neg = M− (negativo)

## Rotation and releases
ui.props.rotation = Rotação
ui.props.release_start = Ligação no início
ui.props.release_end = Ligação no fim
ui.rel.rigid = Rígida
ui.rel.pinned = Rotulada
ui.rel.major = Libera eixo forte
ui.rel.minor = Libera eixo fraco
ui.form.pinned = Extremidades rotuladas
ui.sel.rotate90 = Girar 90°
ui.sel.pin_all = Rotular extremidades
ui.sel.rigid_all = Ligações rígidas
ui.intent.rotate = Girar { $element } ({ $deg }°)
ui.intent.releases = Ligações de { $element }

## Combined axial and bending
check.combined = Flexo-compressão (N + M)
check.oblique_bending = Flexão composta oblíqua (N + Mx + My)
note.zy_estimated = Módulo plástico no eixo fraco estimado pela geometria do perfil.
note.envelope_moments = Momentos máximos da combinação tomados juntos, mesmo que ocorram em pontos diferentes (a favor da segurança).
step.n_sd = Força normal solicitante de cálculo
step.n_ratio = Relação de força normal
step.mx_sd = Momento solicitante, eixo forte
step.my_sd = Momento solicitante, eixo fraco
step.zy = Módulo plástico (eixo de menor inércia)
step.my_rd = Momento resistente de cálculo, eixo fraco
step.interaction = Equação de interação
step.limit = Limite
step.d_prime = Distância da armadura à face
step.m1d_min = Momento mínimo de 1ª ordem
step.mrd_x = Momento resistente, eixo forte (com Nd)
step.mrd_y = Momento resistente, eixo fraco (com Nd)

## Loads
ui.load.member = Distribuída na barra
ui.load.nodal = Nodal (concentrada)
ui.load.new_case = Novo caso
ui.load.direction = Direção
ui.load.gravity = Gravidade
ui.load.position = Posição (nó)
ui.load.force = Força
ui.load.nodal_hint = Força global aplicada num nó (extremidade de barra). Forças horizontais testam o contraventamento.
ui.nature.permanent = permanente
ui.nature.variable = variável
ui.nature.wind = vento
ui.nature.accidental = excepcional
ui.intent.load_case = Criar caso de carga { $case }
ui.intent.nodal_load = Carga nodal ({ $case })

## Exports
ui.action.export_ifc = Exportar IFC…
ui.action.export_dxf = Exportar DXF (vista atual)…
ui.err.dxf_needs_2d = Abra uma planta ou elevação para exportar DXF.

## Lateral-torsional and local buckling
note.lb_member_length = Comprimento destravado Lb = comprimento da barra (defina steel.design.lb se houver travamentos).
note.cb_one = Fator de modificação Cb = 1,0 (a favor da segurança).
note.slender_web = Alma esbelta (h/tw > 5,70√(E/fy)): Anexo H não implementado.
step.mr = Momento correspondente ao início do escoamento
step.lb = Comprimento destravado
step.cb = Fator de modificação para diagrama não uniforme
step.lambda_ltb = Esbeltez para FLT
step.lambda_p = Esbeltez limite plástica
step.lambda_r = Esbeltez limite inelástica
step.m_flt = Momento resistente à FLT
step.lambda_flange = Esbeltez da mesa
step.m_flm = Momento resistente à FLM
step.lambda_web = Esbeltez da alma
step.m_fla = Momento resistente à FLA
ui.props.lb = Comprimento destravado Lb
ui.props.lb_hint = Distância entre travamentos laterais da mesa comprimida; L = comprimento da barra.
ui.intent.bracing = Travamento lateral de { $element }

## AISC 360 and EN 1993-1-1
note.no_slender_elements = Sem elementos esbeltos na compressão (E7 não verificada).
note.deflection_total = Limite L/360 aplicado à flecha da combinação de serviço.
note.class4 = Seção classe 4: EN 1993-1-5 não implementada.
note.linear_interaction = Interação linear N + M (a favor da segurança) em vez dos fatores k de 6.3.3.
note.deflection_national_annex = Limite L/250 (valor usual; confira o Anexo Nacional).
step.lp = Comprimento limite plástico
step.lr = Comprimento limite inelástico
step.phi = Fator de resistência
step.slenderness = Esbeltez
step.fe = Tensão de flambagem elástica
step.fcr = Tensão crítica
step.mcr = Momento crítico elástico de FLT
step.alpha = Fator de imperfeição
step.class = Classe da seção

## ACI 318-19 / EN 1992-1-1 (concreto, outros workspaces)
check.flexure_bottom = Flexão, momento positivo (armadura inferior)
check.flexure_top = Flexão, momento negativo (armadura superior)
note.below_minimum_steel = Armadura fornecida abaixo da mínima da norma.
note.ductility_exceeded = Linha neutra além do limite de ductilidade (x/d > 0,45); resistência não considerada.
note.no_bars_at_face = Sem barras na face tracionada.
note.vc_simplified = Resistência simplificada do concreto ao cisalhamento (força normal desprezada).
step.av = Área de estribos por espaçamento
step.beta1 = Fator de profundidade do bloco de tensões
step.block_depth = Profundidade do bloco de tensões
step.eps_t = Deformação líquida de tração
step.k_size = Fator de efeito de escala
step.rho = Taxa de armadura longitudinal
step.stirrup = Diâmetro do estribo
step.vc = Resistência do concreto ao cisalhamento
step.vs = Resistência dos estribos ao cisalhamento
step.x_over_d = Profundidade relativa da linha neutra
note.as_assumed_aci = Pilar sem barras informadas: armadura longitudinal de 1 % de Ag assumida.
note.as_assumed_ec2 = Pilar sem barras informadas: armadura longitudinal de 0,2 % de Ac assumida.
note.bars_lumped_faces = Barras do pilar concentradas metade em cada face (barras laterais não contadas à parte).
note.column_bars_provided = Barras informadas do pilar consideradas.
note.linear_load_contour = Flexão oblíqua com contorno de carga linear (α = 1, conservador).
note.min_eccentricity_ec2 = Excentricidade mínima e0 = max(h/30; 20 mm) aplicada em cada eixo.
note.phi_compression_controlled = φ = 0,65 (controlado por compressão) usado em toda a curva de interação (conservador).
note.theta_variable = Inclinação variável da biela, melhor ângulo com 1 ≤ cot θ ≤ 2,5.
step.as_column = Armadura longitudinal do pilar
step.biaxial_exponent = Expoente da flexão oblíqua
step.cot_theta = Inclinação da biela cot θ
step.e0 = Excentricidade mínima
step.p0 = Resistência axial nominal

## IS 800 / IS 456 (Índia)
note.as_assumed_is456 = Pilar sem barras informadas: armadura longitudinal de 0,8 % de Ag assumida.
note.linear_interaction_is800 = Interação P + M linear (conservadora) em vez dos fatores de 9.3.2.2.
note.over_reinforced = Seção superarmada (xu > xu,max): resistência limitada a Mu,lim.
note.slender_section = Seção esbelta (classe 4): não coberta.
note.tau_c_formula = τc pela forma fechada da Tabela 19 usada no SP 16.
step.beta_b = Fator de seção βb
step.fcc = Tensão crítica elástica de flambagem
step.mrd_ltb = Resistência à flambagem lateral com torção
step.tau_c = Tensão de cisalhamento do concreto τc

## Esbeltez de pilares (efeitos de 2ª ordem)
note.additional_moment_k1 = Momentos adicionais sem o fator de redução k (k = 1, conservador).
note.braced_column = Pilar contraventado (nós fixos): apenas efeitos locais de 2ª ordem.
note.creep_not_included = Fluência não incluída na curvatura (Kφ = 1).
note.slenderness_over_90 = Esbeltez acima de 90: o método aproximado não se aplica (não verificado).
step.alpha_b = Fator de momento equivalente αb
step.cm = Fator de momento equivalente Cm
step.delta = Fator de amplificação δ
step.ei_eff = Rigidez efetiva à flexão
step.imperfection = Excentricidade por imperfeição geométrica
step.kr = Fator de correção da curvatura Kr
step.lambda1 = Esbeltez limite
step.m1d_a = Momento de 1ª ordem de cálculo
step.m2d = Momento de 2ª ordem
step.md_tot = Momento total de cálculo
step.nu = Força normal relativa ν

## Ligações metálicas
cmd.create_connection = Criar ligação metálica
check.anchor_shear = Cisalhamento dos chumbadores
check.base_plate_bending = Flexão da placa de base (espessura)
check.bolt_bearing_plate = Pressão de contato dos parafusos na chapa
check.bolt_bearing_web = Pressão de contato dos parafusos na alma da viga
check.bolt_shear = Cisalhamento dos parafusos
check.concrete_bearing = Pressão no concreto sob a placa de base
check.plate_shear_rupture = Ruptura da chapa por cisalhamento (seção líquida)
check.plate_shear_yield = Escoamento da chapa por cisalhamento (seção bruta)
check.weld = Soldas de filete
note.base_plate_axial = Placa de base verificada à compressão e ao cortante; momento na base não considerado.
note.bolt_group_elastic = Grupo de parafusos pelo método elástico, com a excentricidade a partir da face do apoio.
note.end_plate_shear_only = A extremidade da barra não é rotulada: a chapa de topo é verificada só ao cortante.
note.fc_default = Resistência do concreto da fundação não informada: 25 MPa adotados.
note.lever_default = Linha de parafusos a 50 mm da face do apoio adotada.
note.no_friction = Cortante resistido só pelos chumbadores (sem atrito).
note.web_far_from_edges = Contato na alma da viga com os parafusos longe das bordas da alma.
note.weld_two_sides = Soldas de filete nos dois lados da chapa, resistindo só ao cortante.
step.bearing_rd = Resistência à pressão de contato por parafuso
step.bearing_strength = Resistência do concreto à pressão de contato
step.bolt_count = Número de parafusos
step.bolt_force = Força no parafuso mais solicitado
step.bolt_shear_rd = Resistência ao cisalhamento por parafuso
step.edge_distance = Distância à borda transversal à força
step.end_distance = Distância à borda na direção da força
step.fc = Resistência do concreto
step.lever = Excentricidade da linha de parafusos
step.net_area = Área líquida de cisalhamento
step.plate_height = Altura da chapa
step.plate_thickness = Espessura da chapa
step.plate_thickness_req = Espessura necessária da chapa
step.pressure = Pressão de contato
step.projection = Balanço da placa
step.v_sd = Cortante de cálculo na extremidade da barra
step.web_thickness = Espessura da alma
step.weld_area = Área da garganta da solda
step.weld_rd = Resistência da solda
ui.props.connection = Ligação
ui.props.template = Modelo
ui.props.connects = Liga
ui.props.plate = Chapa
ui.props.bolts = Parafusos

## Lajes (grelha)
cmd.create_slab = Criar laje
check.slab_bottom_x = Flexão da laje, armadura inferior em X
check.slab_bottom_y = Flexão da laje, armadura inferior em Y
check.slab_top_x = Flexão da laje, armadura superior em X
check.slab_top_y = Flexão da laje, armadura superior em Y
note.slab_grillage = Laje analisada por analogia de grelha (momentos por metro com média em faixas de 1 m, sem acoplamento de Poisson).
note.slab_as_min_assumed = Laje sem armadura informada: armadura mínima da norma adotada.
step.as_slab = Armadura por metro
step.m_slab = Momento de cálculo por metro

## Lista de materiais
report.materials = Lista de materiais
bom.steel = Perfis de aço
bom.concrete = Concreto
bom.rebar = Armaduras
bom.plates = Chapas das ligações
bom.bolts = Parafusos e chumbadores
bom.grade = Aço
bom.profile = Perfil
bom.class = Classe
bom.element = Elementos
bom.connection = Ligação
bom.standard = Norma
bom.kind.beams = vigas
bom.kind.columns = pilares
bom.kind.braces = diagonais
bom.kind.slabs = lajes
bom.total_steel = Aço
bom.total_plates = Chapas
bom.total_concrete = Concreto
bom.total_rebar = Armadura
bom.note = Quantidades líquidas: comprimentos entre nós, barras do quadro de ferros (sem traspasse ou ancoragem; estribos com dois ganchos), sem perdas.

## Rastreabilidade do relatório
report.trace = Rastreabilidade
report.fingerprint = Impressão digital do modelo (SHA-256)
report.revision = Revisão do modelo
report.workspace = Workspace
report.solver = Solver
report.codes = Normas
report.verify_hint = Confira se este relatório corresponde a um projeto com: stcad report projeto.stcad --verify relatorio.html
report.last_change = Última alteração na rev { $rev } por { $author }: { $intent }

## Sapatas
cmd.create_footing = Criar sapata
check.soil_bearing = Tensão no solo
check.footing_flexure_x = Flexão da sapata, armadura em X
check.footing_flexure_y = Flexão da sapata, armadura em Y
check.punching = Punção
note.soil_meyerhof = Tensão no solo na área efetiva (B − 2ex)·(L − 2ey), combinação rara de serviço, peso da sapata incluído.
note.punching_centric = Punção centrada (transferência de momento não incluída); reação do solo dentro do contorno descontada.
step.eccentricity = Excentricidade da carga
step.footing_weight = Peso próprio da sapata
step.soil_allowable = Tensão admissível do solo
step.perimeter = Perímetro crítico
step.v_punch = Força de punção
step.v_stress = Tensão de cisalhamento na punção
step.v_stress_rd = Resistência à punção
step.size_factor = Fator de efeito de escala λs
step.ks = Fator de forma do pilar ks
bom.kind.footings = sapatas
ui.connect.host = Hospedar agentes neste app (escritor único)
ui.connect.host_hint = Ligado, o `stcad mcp` deste projeto passa pelo app: os agentes trabalham no que você vê, as propostas aparecem na hora e só o app grava o arquivo.
ui.connect.hosting = Hospedando · { $count } agente(s) conectado(s)
check.slab_punching = Punção da laje junto ao pilar
note.punching_slab = Punção de laje lisa: perímetro crítico cortado pela laje nas bordas e cantos, carga da laje dentro dele não descontada, transferência de momento não incluída.
note.punching_rho_min = Sem armadura superior nas duas direções: ρ = 0,15 % adotado na resistência à punção.
step.perimeter_fraction = Parcela do perímetro dentro da laje
check.as_min_column = Armadura mínima do pilar
report.schedule = Quadro de ferros
report.mark = Posição
report.role = Barras
note.demo_plugin = Plugin de exemplo (demonstração do protocolo, não é uma norma).
step.stress = Tensão
step.allowable_stress = Tensão admissível
step.w_el = Módulo resistente elástico

## Command registry (palette, menus, tooltips)
ui.cmd.need_project = Abra ou crie um projeto primeiro.
ui.cmd.need_selection = Selecione um ou mais elementos primeiro.
ui.cmd.export_report = Exportar memória de cálculo (HTML)…
ui.cmd.grids = Eixos da grade…
ui.cmd.select_similar = Selecionar semelhantes (mesma seção)
ui.cmd.select_kind = Selecionar todos do mesmo tipo
ui.cmd.select_clear = Limpar seleção
ui.cmd.zoom_selection = Aproximar da seleção
ui.cmd.checks = Verificações de projeto
ui.cmd.diagram_moment = Diagrama de momento fletor
ui.cmd.diagram_shear = Diagrama de esforço cortante
ui.cmd.diagram_axial = Diagrama de esforço normal
ui.cmd.color_utilization = Colorir por aproveitamento
ui.cmd.color_material = Colorir por material
ui.cmd.proposals = Propostas do agente
ui.cmd.history = Histórico
ui.cmd.connect = Conectar um agente de IA…
ui.cmd.view_3d = Vista 3D
ui.cmd.view_iso = Vista isométrica
ui.cmd.view_top = Vista superior
ui.cmd.view_front = Vista frontal
ui.cmd.view_side = Vista lateral
ui.cmd.fit = Enquadrar tudo
ui.cmd.level_up = Próximo nível ou eixo
ui.cmd.level_down = Nível ou eixo anterior
ui.cmd.toggle_grid = Mostrar ou ocultar grade
ui.cmd.toggle_loads = Mostrar ou ocultar cargas
ui.cmd.toggle_labels = Mostrar ou ocultar rótulos
ui.cmd.theme_dark = Tema: escuro
ui.cmd.theme_light = Tema: claro
ui.cmd.theme_system = Tema: seguir o sistema
ui.cmd.lang_pt = Idioma: Português (Brasil)
ui.cmd.lang_en = Idioma: English (US)
ui.cmd.units_si = Unidades: SI (m, kN, MPa)
ui.cmd.units_mks = Unidades: MKS (m, tf, kgf/cm²)
ui.cmd.units_imperial = Unidades: imperiais (ft, kip, ksi)
ui.cmd.help = Ajuda e atalhos

## Workspace panels
ui.panel.viewport = Modelo
ui.panel.navigator = Navegador
ui.panel.views = Vistas
ui.panel.properties = Propriedades
ui.panel.checks = Verificações
ui.panel.analysis = Esforços
ui.panel.issues = Problemas
ui.panel.history = Histórico
ui.panel.proposals = Propostas
ui.cmd.panel.navigator = Mostrar ou ocultar painel: Navegador
ui.cmd.panel.views = Mostrar ou ocultar painel: Vistas
ui.cmd.panel.properties = Mostrar ou ocultar painel: Propriedades
ui.cmd.panel.checks = Mostrar ou ocultar painel: Verificações
ui.cmd.panel.analysis = Mostrar ou ocultar painel: Esforços
ui.cmd.panel.issues = Mostrar ou ocultar painel: Problemas
ui.cmd.panel.history = Mostrar ou ocultar painel: Histórico
ui.cmd.panel.proposals = Mostrar ou ocultar painel: Propostas
ui.layout.modeling = Layout: modelagem
ui.layout.analysis = Layout: análise
ui.layout.review = Layout: revisão de agente
ui.layout.reset = Restaurar layout padrão
ui.ribbon.group.panels = Painéis
ui.rb.layout = Layout

## Context menus, visibility and status bar
ui.cmd.hide = Ocultar selecionados
ui.cmd.isolate = Isolar selecionados
ui.cmd.show_all = Mostrar tudo
ui.cmd.need_hidden = Nada está oculto.
ui.menu.cancel_tool = Cancelar ferramenta
ui.menu.undo_point = Desfazer primeiro ponto
ui.menu.check_report = Memória de cálculo
ui.menu.no_checks = Ainda não há verificação para este elemento.
ui.menu.color_by = Colorir por
ui.menu.copy_message = Copiar mensagem
ui.menu.create = Criar
ui.menu.diagrams = Diagramas
ui.menu.filter_code = Só verificações { $code }
ui.menu.go_to_element = Ir para o elemento
ui.menu.isolate_level = Isolar este nível
ui.menu.open_plan = Abrir planta
ui.menu.select = Selecionar
ui.menu.select_in_model = Selecionar no modelo
ui.menu.select_level = Selecionar elementos do nível
ui.menu.selection_count = { $n } elementos selecionados
ui.menu.show = Mostrar
ui.menu.views = Vistas
ui.rb.check_report = Memória de|cálculo
ui.rb.hide = Ocultar
ui.rb.isolate = Isolar
ui.rb.properties = Propriedades
ui.rb.show_all = Mostrar tudo
ui.ribbon.group.inspect = Inspecionar
ui.ribbon.group.visibility = Visibilidade
ui.status.ready = Pronto
ui.status.log_hint = Clique para ver as mensagens recentes
ui.status.log_empty = Nenhuma mensagem ainda.
ui.status.first_point = clique o primeiro ponto · Esc cancela
ui.status.second_point = clique o segundo ponto · Esc cancela
ui.status.checks_ok = { $n } verificações OK
ui.status.fails = { $n } verificações reprovadas
ui.status.hidden = { $n } ocultos
ui.status.proposals = { $n } propostas

## Properties grid and navigator
ui.cmd.rename = Renomear (editar marca)
ui.props.cat.identity = Identidade
ui.props.cat.section = Seção
ui.props.cat.geometry = Geometria
ui.props.cat.releases = Vinculações
ui.props.cat.design = Parâmetros de projeto
ui.props.cat.contents = Conteúdo
ui.props.cover_label = Cobrimento
ui.props.filter = Buscar propriedade…
ui.props.kind = Tipo
ui.props.mark_empty = A marca não pode ficar vazia.
ui.props.worst = Verificação determinante
ui.tree.group_by = Agrupar por
ui.tree.by_level = Por nível
ui.tree.by_kind = Por tipo
ui.tree.by_section = Por seção
ui.tree.by_status = Por status de verificação
ui.tree.status.fail = Reprovados ou com erros
ui.tree.status.high = Taxa acima de 0,9
ui.tree.status.ok = Aprovados
ui.tree.status.unchecked = Não verificados
ui.tree.toggle_visibility = Mostrar ou ocultar nas vistas

## Quick access, ribbon and help
ui.qat.add = Adicionar à barra de acesso rápido
ui.qat.remove = Remover da barra de acesso rápido
ui.cmd.toggle_ribbon = Recolher ou expandir o ribbon
ui.cmd.cancel = Cancelar a ferramenta / limpar a seleção
ui.help.shortcuts = Atalhos de teclado
ui.status.warnings = avisos
