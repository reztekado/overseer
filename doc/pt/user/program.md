<!-- en: 2434a93e0ba29336 -->
# Usar o programa

O overseer é um único arquivo de programa. Você o inicia no terminal do Linux ou no console do Windows.

Esta versão contém só a base do programa. Ela mede sinais de teste que ela mesma calcula. Ela ainda não consegue medir streams da internet nem estações FM, e ainda não tem a página web.

## Iniciar e parar

| Comando | Tarefa |
|---|---|
| `overseer` | Inicia o overseer. Ele aguarda, e nenhuma fonte está ativa |
| `overseer measure sim:tone --time 30s` | Mede um sinal de teste por 30 segundos e grava um relatório |
| `overseer config check` | Procura erros no arquivo de configuração |
| `overseer config show` | Mostra cada configuração, e de onde vem o seu valor |
| `overseer config path` | Mostra onde estão os arquivos |
| `overseer config update` | Adiciona as configurações que não estão no arquivo de configuração. O seu texto permanece |
| `overseer --help` | Mostra a ajuda |
| `overseer --version` | Mostra a versão |

No terminal do Linux, vá para a pasta do programa e digite `./overseer`. No console do Windows, digite `.\overseer`.

Para parar o overseer, tecle q. Ctrl+C tem o mesmo efeito. Se o overseer estiver medindo nesse momento, ele primeiro completa os resultados e grava o relatório. Um segundo Ctrl+C interrompe o overseer imediatamente, sem um relatório.

Se você fechar a janela do console do Windows, o Windows para o overseer quase imediatamente. Nesse caso, pode não haver um relatório.

Você pode adicionar estas opções a cada comando:

| Opção | Tarefa |
|---|---|
| `--language pt` | Usa o português. O padrão é o inglês (`en`) |
| `--debug` | Liga o modo de depuração |

## Sinais de teste

Um sinal de teste tem valores conhecidos. Use-o para verificar se o overseer funciona corretamente no seu computador.

| Fonte | Sinal | Resultado correto |
|---|---|---|
| `sim:tone` | Um tom de 1 kHz nos dois canais | Loudness integrado e pico real: -23,0 |
| `sim:noise` | Ruído branco, diferente nos dois canais | Os mesmos valores a cada vez, se o tempo for o mesmo |
| `sim:silence` | Silêncio | Nenhum loudness |

O overseer calcula um sinal de teste mais rápido que o tempo real. Por isso, `--time 10m` precisa de só alguns segundos. O tempo pode ter as unidades `s`, `m` e `h`. Sem `--time`, o overseer usa o tempo do arquivo de configuração.

## Arquivos

Todos os arquivos do overseer ficam na pasta do programa. Você pode colocar essa pasta em um pendrive e usá-la em outro computador. O overseer precisa de permissão para gravar nessa pasta.

| Arquivo ou pasta | Conteúdo |
|---|---|
| `overseer-config.txt` | O arquivo de configuração |
| `overseer-data/reports` | Os relatórios, como arquivos JSON |
| `overseer-data/logs` | O log. O arquivo mais novo é `overseer.log`. Há no máximo 10 arquivos de 10 MB |
| `overseer-data/config-backup` | As últimas 10 versões do arquivo de configuração |
| `overseer-data/debug` | Os arquivos do modo de depuração |

Só um overseer de cada vez pode usar uma pasta. Para iniciar um segundo, copie o programa para outra pasta.

## Arquivo de configuração

O overseer cria o arquivo `overseer-config.txt` na primeira execução. Você pode alterá-lo com o Bloco de Notas ou outro editor de texto. Os comentários no arquivo descrevem cada configuração.

| Configuração | Tarefa | Padrão |
|---|---|---|
| `language` | O idioma das mensagens: `'en'` ou `'pt'` | `'en'` |
| `time_s` em `[measure]` | O tempo de uma medição em segundos, se o comando não tem `--time` | `600` |
| `enabled` em `[debug]` | O modo de depuração: `true` ou `false` | `false` |
| `max_size_mb` em `[debug]` | O tamanho máximo de todos os arquivos de depuração juntos, em MB | `1000` |

Se o arquivo tiver um erro, o overseer mostra a linha e, se possível, a forma correta. Ele nunca usa um valor diferente sem uma mensagem:

- Na inicialização, um erro impede que o overseer inicie.
- Enquanto o overseer aguarda, ele lê o arquivo alterado em alguns segundos. Se o arquivo tiver um erro, o overseer continua com os últimos valores corretos.

Se o arquivo não estiver mais no lugar, o overseer não cria um novo, porque você perderia as suas configurações. Ele mostra a cópia mais nova em `overseer-data/config-backup`.

## Modo de depuração

Use o modo de depuração para achar uma falha. Ele grava mais detalhes e não altera os resultados. Cada sessão tem a sua própria pasta em `overseer-data/debug`, com estes arquivos:

| Arquivo | Conteúdo |
|---|---|
| `debug-00001.log` | O log com mais detalhes |
| `performance-00001.jsonl` | Velocidade e memória, uma linha por segundo |
| `system.json` | A versão do sistema e o tipo do processador |
| `config.txt` | Uma cópia do arquivo de configuração |

Depois de 10 MB, começa um novo arquivo com o número seguinte. Se todas as sessões juntas ficarem maiores que o limite, o overseer apaga os arquivos mais antigos. O overseer nunca envia esses arquivos. Antes de enviá-los a uma pessoa, leia-os: por exemplo, o log mostra a pasta do programa.

## Códigos de saída

Um script pode ler o código de saída do overseer:

| Código | Significado |
|---|---|
| 0 | O overseer fez a tarefa, ou você o parou |
| 2 | O comando ou o arquivo de configuração está errado, ou o overseer não consegue gravar na sua pasta |
| 3 | Não há uma medição, ou você parou o overseer imediatamente |
| 5 | Erro interno, ou o overseer não consegue gravar o relatório |

Os códigos 1 e 4 são para a comparação com limites, que vem mais tarde.
