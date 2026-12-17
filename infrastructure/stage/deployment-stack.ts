import { Construct } from 'constructs';
import { Stack, StackProps } from 'aws-cdk-lib';
import { StageName } from '@orcabus/platform-cdk-constructs/shared-config/accounts';
import { QueryApi, QueryApiConfig } from './query-api';

export interface FileManagerV2StackProps extends StackProps {
  stage: StageName;
  /** The Query API's configuration. */
  queryApi?: QueryApiConfig;
}

/** The application stack for the v2 filemanager core. */
export class FileManagerV2Stack extends Stack {
  constructor(scope: Construct, id: string, props: FileManagerV2StackProps) {
    super(scope, id, props);

    if (props.queryApi) {
      new QueryApi(this, 'QueryApi', { stage: props.stage, ...props.queryApi });
    }
  }
}
