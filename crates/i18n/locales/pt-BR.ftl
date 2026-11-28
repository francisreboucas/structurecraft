# pt-BR — terminologia alinhada às normas ABNT e ao vocabulário usual de escritórios brasileiros.

## Problemas de consistência
issue.none = Nenhum problema de consistência.
issue.zero_length = O elemento { $element } tem comprimento nulo.
issue.missing_level = O elemento { $element } referencia um pavimento inexistente.
issue.bad_area = O elemento { $element } tem contorno ou espessura inválidos.
issue.dangling_ref = { $element } referencia a entidade inexistente { $target }.
issue.duplicate_name = A marca { $name } está em mais de um elemento.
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
