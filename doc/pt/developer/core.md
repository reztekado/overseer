<!-- en: 26e660ba13085ac7 -->
# Programa principal

O crate `crates/overseer` é o programa que o usuário inicia. Ele contém a linha de comando, o arquivo de configuração, os logs, o modo de depuração, e a inicialização e a parada. As medições ficam nos outros crates, e elas não conhecem este crate.

Esta é a etapa 1 do programa. Ela mede só sinais de teste. Streams, estações FM, a página web e um processo para cada fonte vêm mais tarde.

## Módulos

| Módulo | Tarefa |
|---|---|
| `main` | Os comandos, e a sequência de inicialização e parada |
| `cli` | A linha de comando, com a ajuda e os erros em dois idiomas |
| `config` | O arquivo de configuração |
| `console` | Toda a saída para o console. Não use `println!` em outro lugar |
| `exit` | Os códigos de saída |
| `folders` | A posição de todos os arquivos, e a trava da pasta de dados |
| `language` | Inglês e português |
| `log` | O log e os arquivos do modo de depuração |
| `measure` | A medição de uma fonte |
| `stop` | A tecla q, Ctrl+C e os sinais |
| `system` | Dados sobre o computador, para o modo de depuração |
| `time` | Datas e horas como texto |

## Arquivos

O overseer grava só na pasta do programa. Obtenha cada caminho de `Folders`. Não use a pasta do usuário, a pasta temporária do sistema nem a pasta atual. Grave um relatório ou uma configuração com `Folders::write_complete`, para que um arquivo nunca fique incompleto.

Se você usar `cargo run`, a pasta do programa é `target/debug`. Os arquivos do overseer ficam lá.

## Textos

- As mensagens para o usuário têm um texto em inglês e um em português. Escreva os dois juntos com `Language::pick`.
- O log, os nomes dos comandos e os nomes das configurações são sempre em inglês.
- O overseer não usa o idioma do sistema operacional.

## Adicionar uma configuração

1. Adicione a configuração à lista `SETTINGS` em `config/definition.rs`. Coloque-a junto das outras configurações da sua parte. Escreva a unidade no nome, por exemplo `time_s`.
2. Adicione uma função a `Settings` em `config/mod.rs`.
3. Adicione a configuração à página [Usar o programa](../user/program.md) nos dois idiomas.

O leitor, os erros e os comentários no arquivo usam essa lista. Um arquivo antigo não tem a nova configuração. Nesse caso, o overseer mostra o nome e o valor padrão dela, e `overseer config update` a adiciona.

Nunca use um valor padrão no lugar de um valor errado. Mostre o erro.

## Log

Uma thread grava todos os arquivos de log. As outras threads colocam as suas linhas em uma fila e nunca esperam. Se a fila estiver cheia, a linha é perdida, e o log mostra o número de linhas perdidas. As linhas comuns vão para o disco uma vez por minuto, para proteger um pendrive. Os avisos e os erros vão imediatamente.

Cada linha tem um código fixo, por exemplo `config-error`. Não grave senhas no log.

Use `Log::debug` e `Log::performance` para o modo de depuração. Elas recebem uma função, e por isso quase não consomem tempo enquanto o modo de depuração está desligado. O modo de depuração não pode alterar um resultado: um teste compara os dois relatórios.

## Medição

Uma thread lê a fonte, e outra thread mede. Entre as duas há uma fila de tamanho fixo. A thread de um sinal de teste espera se a fila estiver cheia. Uma fonte ao vivo não pode esperar: ela deve contar a perda, e o relatório deve mostrá-la.

O relatório é um arquivo JSON. Os seus tipos estão em `crates/overseer-report`. Os nomes dos valores contêm a unidade. Se você mudar o significado de um valor ou remover um, aumente `FORMAT`.

## Parada

O primeiro pedido completa os resultados e grava o relatório. Um segundo Ctrl+C para o processo imediatamente, com o código 3. A tecla q não pode fazer isso, porque uma tecla que o usuário mantém pressionada chega muitas vezes.

Enquanto o overseer lê teclas individuais, o terminal fica em outro modo. `restore_terminal` o restaura, também depois de um erro interno.

## Testes

`crates/overseer/tests/program.rs` inicia o programa completo na sua própria pasta. A tecla q precisa de um terminal real, e por isso os testes automáticos examinam só a função que recebe a tecla. Depois de uma mudança em `stop`, faça isto manualmente no Fedora e no Windows:

1. Inicie `overseer` e tecle q.
2. Inicie `overseer measure sim:tone --time 700h` e tecle q. O relatório deve estar lá.
3. Repita os dois passos com Ctrl+C.
4. Verifique se o terminal funciona normalmente depois de cada passo.
